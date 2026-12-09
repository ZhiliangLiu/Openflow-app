# Openflow 设计语言

本文规定 Openflow 桌面端的视觉与动效语言：原则、表现力分级、颜色与强调色的用法、字体角色、材质与层级、圆角、间距节奏、图标，以及完整的动效令牌和 GPUI 下的可行性边界。所有数值以主题令牌命名，换配色（Palette）、风格（Style）或明暗（Appearance）时由令牌统一改变外观。按场景查找规则见 [设计文档索引](README.md)。

- 现有 30 个颜色令牌、几何令牌、尺寸表和各控件量测值由 [设计规范](DESIGN_SPEC.md) 拥有，本文只引用。
- 什么场景用什么组件、浮层与表单规则、各类状态的交互由 [交互规范](UX_GUIDELINES.md) 拥有。
- 共享组件的接口与新增令牌的 Rust 落位由 [组件接口](COMPONENTS.md) 拥有。
- 各界面需要达到的目标由 [界面目标](SCREENS.md) 拥有。
- 外壳区域、页面原型、分栏与窗口尺寸由 [页面布局](LAYOUT.md) 拥有；图片、视频、音频的呈现由 [媒体呈现](MEDIA.md) 拥有；搜索、多选、拖放、长任务、AI、画布等通用交互模式由 [通用模式](PATTERNS.md) 拥有；文案语气与数据格式由 [文案与格式](WRITING.md) 拥有。

尺寸为 GPUI 逻辑 px。标记 **NEW** 的令牌或 API 尚不存在于 `library/theme/src/`，由 [组件接口 · 新增主题令牌](COMPONENTS.md#新增主题令牌) 给出落位。

## 原则

Openflow 是灵感与创作的工作台。界面分两层：**工具层**（工具栏、菜单、设置、表单、日志、状态栏）冷静、精确，退到作品后面；**内容层与创作时刻**（首页、项目封面、画布、媒体、生成结果、首次运行、空状态）有表情、有温度。工具层的克制是为了让内容层出彩，不是让每一屏都像同一个控制台。页面按用途长得不同，每块表面允许多少个性由 [表现力分级](#表现力分级) 决定。

| 原则 | 规则 | 违背时的样子 |
| --- | --- | --- |
| 冷静的工具，有表情的作品 | 工具层只用中性色和一个强调色；色彩、渐变、大字号、生成图形与庆祝动效留给内容层和创作时刻，按表现力分级取用。 | 设置页铺渐变；或者首页、项目、素材、插件都是同一种灰色卡片网格，看不出是创作工具。 |
| 页面因用途而不同 | 每个页面按 [页面原型](LAYOUT.md#页面原型) 构图：首页以问候和输入为主角，浏览页以作品图像为主角，设置页以表单为主角，画布以作品为主角。 | 首页、项目、素材、插件四页截图缩小后分不出来。 |
| 每屏一个主角 | 每屏最多一个实心主按钮、最多一个英雄元素（问候区、特色行、大图、生成图形、生成结果）。其他操作降为 Outline / Ghost。 | 连接器页一屏三个实心蓝按钮；首页同时有渐变底、插画和庆祝动画。 |
| 节奏与对比 | 间距只取 4 px 网格上的固定档，面板底边、内容左缘、操作右缘对齐到同一组线；内容层用尺寸对比制造重心：一个大的、几个小的。 | 左右两栏底边不齐；所有卡片一样大、所有标题一样大，页面没有重心。 |
| 层次靠光，不靠线 | 浮起的表面用投影和顶部内高光表达；同一表面内部用发丝线分隔，不叠第二圈边框。 | 卡中卡双边框；深色菜单边缘发糊。 |
| 动效解释变化，也庆祝完成 | 输入反馈即时；状态变化短而有方向；空闲时画面静止。创作里程碑（首个项目、生成完成、导出完成）有一次短暂的庆祝，从不推迟下一步操作。 | 菜单打开前先播动画；空闲时连线持续流动；每次保存都放彩带。 |
| 每个状态都完整 | 空、加载、错误、成功都是设计过的构图，说明发生了什么、下一步做什么；内容层的空状态带生成图形。 | 600 px 空白下只有一行灰字。 |
| 精确 | 数字用等宽字体对齐；图标列、快捷键列在整组菜单里对齐；控件同排同高。 | 同一行输入框 24 高、选择器 21 高。 |
| 像人一样说话 | 文案写给创作者：动词开头，说清结果，不责备用户；创作时刻可以有温度，工具层保持简短（[文案与格式](WRITING.md)）。 | "操作失败（-3）"；"恭喜您！！！" |

## 表现力分级

每类表面有固定的表现力级别。级别决定能用哪些表现工具、同屏能放几个表现元素。一个界面由多个区域组成时（工作区 = E0 顶栏 + E1 文件树 + E2 画布），每个区域按自身级别取用，整屏合计不超过 3 个表现元素。

| 级别 | 名称 | 表面 | 允许 | 不允许 |
| --- | --- | --- | --- | --- |
| E0 | 工具 | 设置页、表单、Dialog、菜单、Popover、Tooltip、日志、表格、状态栏、工作区顶栏与标签条、画布工具条、命令面板 | 中性色与强调色预算；状态色；功能性动效 | 渐变、生成图形、`Display` / `Hero` 字号、庆祝、分类色面积 |
| E1 | 内容 | 项目页、素材页、插件页、文档编辑区、AI 对话、检查器、文件树 | 作品图像主导的卡片；分类色标记；封面生成图形；一个特色行或大小混排；`SectionTitle` | 页面底纹渐变、`Display` / `Hero` 字号、粒子级庆祝 |
| E2 | 创作 | 画布、生成结果、媒体查看器、首页输入区、白模预演 | 分类色节点；`accent_glow()` 活动辉光；生成揭示动效；一个 `accent_gradient()` 生成按钮；结果优先的不对称构图；辉光级庆祝 | 页面底纹渐变、插画 |
| E3 | 门面 | 首页问候区、欢迎页、首次运行、空项目、空素材库、关于页品牌卡、AI 助手空状态 | `Display` / `Hero` 字号；`hero_wash()`；生成图形；首次揭示错峰；粒子级庆祝 | 超出预算的堆叠 |

| 级别 | 同屏表现元素上限 |
| --- | ---: |
| E0 | 0 |
| E1 | 1 |
| E2 | 2 |
| E3 | 3 |

计入预算的表现元素：`hero_wash()` 底纹、`accent_gradient()` 按钮、生成图形、`Display` / `Hero` 标题、正在播放的庆祝、特色行或跨列卡片、`accent_glow()` 外光（活动连线的辉光整体算一个）。作品本身（缩略图、封面图、媒体、节点分类色、生成结果图像）不计数。

### 表现工具

全部由主题令牌驱动；换配色、风格、明暗时随之改变，不引入位图资源。

| 工具 | 令牌 / API | 用法 | GPUI 依据 |
| --- | --- | --- | --- |
| 强调渐变 | **NEW** `AppTheme::accent_gradient()`：`accent.default` → `accent.default` 与 `category(Language)` 各半混合，角度 135° | E2 / E3 每屏至多一个"生成 / 运行"主按钮的填充；生成进度条填充 | `linear_gradient`（`gpui-pre-0.3.15/src/color.rs:865`）；`Background` 可转为 `Fill`（`style.rs:887`） |
| 辉光 | `accent_glow()` | 活动连线、选中节点、刚完成的生成结果外框 | 带颜色的 `box_shadow` |
| 分类色 | `category(Category)` | 节点顶条、素材类型角标、生成结果来源标记、素材页类型计数点 | — |
| 字号对比 | `Display` 32/40、**NEW** `Hero` 40/48 | E3 每屏至多一处；该屏最大字号与正文之比 ≥ 2.4 | 字体角色 |
| 图像主导 | MediaCard（[媒体呈现](MEDIA.md#缩略图与比例)） | 浏览页卡片以图像为主体，文字在下方或底部渐隐遮罩上 | `img` + `ObjectFit::Cover`（`style.rs:29-40`） |
| 版式节奏 | 特色行、跨列卡片、8 + 4 不对称分栏（[页面布局 · 打破网格](LAYOUT.md#打破默认网格)） | 浏览页第一屏、首页、生成结果 | `grid_cols` / `col_span` / `row_span`（`styled.rs:752`、`:836`、`:878`） |
| 生成图形 | **NEW** `GenerativeArt`（[组件接口](COMPONENTS.md#generativeart)） | 项目封面占位、E3 空状态、欢迎页 | `canvas()`（`elements/canvas.rs:10`）+ `PathBuilder::cubic_bezier_to` / `arc_to`（`path_builder.rs:185`、`:196`）+ `paint_path` 接受渐变（`window.rs:5252`） |
| 庆祝 | **NEW** `Celebration`（[组件接口](COMPONENTS.md#celebration)） | 创作里程碑 | `with_animation`（`elements/animation.rs:98`）；粒子由 `canvas()` 内 `paint_quad`（`window.rs:5140`）绘制 |
| 温暖文案 | [文案与格式](WRITING.md) | 问候、空状态、完成提示 | — |

### 生成图形

- 由种子确定（项目 ID、素材 ID、路由名的哈希），同一对象每次一样。
- 构成固定为 3–5 个形状：一个大圆盘（`arc_to` 闭合）、一到两条丝带（`cubic_bezier_to` 围成的带状区域）、一小片点阵。坐标归一化到 0–1，随容器尺寸缩放。
- 颜色取 `cover_gradient(seed)` 的色相对与一个 `category()` 色，不透明度 18%–35%，叠在 `surface.sunken` 上；Light / Dark 分别由令牌求值。
- 静态，不在空闲时动；不含文字；无障碍上视为装饰。
- 路径只在尺寸或种子变化时重建。

### 庆祝

| 里程碑 | 级别 | 形式 |
| --- | --- | --- |
| 首个项目创建完成 | 粒子级 | 进入工作区后，在画布中央的起始提示上播放一次 |
| 新用户第一次生成成功 | 粒子级 | 在结果框上播放 |
| 用户正在看的生成结果完成 | 辉光级 | 结果框外 `accent_glow()` 0 → 1 → 0，同时图像淡入 |
| 一次运行全部节点成功 | 辉光级 | RunBar 多状态按钮的完成态 + 一次辉光 |
| 导出完成 | 图标确认 | 图标确认 + Toast"打开所在文件夹" |

- 辉光级：外光不透明度 0 → 1 用 `motion.normal` + `easing_enter`，保持 `motion.normal`，再 `motion.slow` + `easing_exit` 回到 0。
- 粒子级：辉光级 + 8 个 4 px 圆角方点，颜色依次取 `accent.default` 与五个有色相的分类色，自触发元素中心沿等分角度外移 16–28 px 并淡出，`motion.slow` + `easing_exit`，播放一次。
- 减弱动效：只保留辉光的不透明度变化（`ReducedMotion::Continue`），不播放粒子。
- 限制：同一对象只庆祝一次；任意 10 秒内最多一次；例行操作（保存、复制、设置变更）不庆祝；不出声；不全屏；不遮挡、不拦截输入。

### 防止千篇一律

1. **必须有独特页头的页面**：首页（E3 问候区）、欢迎页（E3）、项目页（"继续创作"特色行）、素材页（类型计数条 + 媒体优先网格）、空项目画布（E3 空状态）、白模预演（预览优先构图）。设置、插件、日志保持标准页头，这是有意的对比。
2. **何时可以打破默认网格**：见 [页面布局 · 打破默认网格](LAYOUT.md#打破默认网格)。搜索、筛选、排序一旦改变，回到规则网格，结果保持可预测。
3. **相邻不重复**：同一页相邻两个区块不使用同一构图（例如两个连续的同尺寸卡片网格）；第二块改为列表、横向滚动行或不同尺寸的卡片。
4. **剪影测试**：验收截图时把首页、项目、素材、插件、欢迎五个路由缩到 240 宽并排，任意两页必须能凭轮廓分辨；分不出时，级别较低的页面调整其表现元素或构图。
5. **预算优先**：超出 [表现元素上限](#表现力分级) 时先删装饰（底纹、插画），再删动效，保留作品与主操作。

## 颜色

### 角色与预算

颜色令牌的取值见 [设计规范 · 颜色令牌](DESIGN_SPEC.md#颜色令牌与-rust-映射)。下表规定每类颜色允许出现的位置。

| 颜色 | 允许 | 禁止 |
| --- | --- | --- |
| `accent.default` | 每屏一个实心主操作；当前导航与选中指示；进度填充；开关开态 | 装饰性描边、提示卡外框、分类色 |
| `accent.text` | 链接、选中项文字、可点击的强调文字 | 正文强调 |
| `accent.subtle` | 用户消息气泡、选中行底、空状态图标容器 | 大面积卡片底色 |
| `border.focus` | 键盘焦点环 | 选中、悬停 |
| `status.*` | 状态点、状态文字、错误描边、危险操作 | 分类、装饰、品牌 |
| 分类色（NEW，见下） | 画布节点类型图标与顶部色条、添加节点菜单的类型图标、素材类型角标与素材页类型计数点、生成结果来源标记（[图标与插画 · 颜色与状态](ICONOGRAPHY.md#颜色与状态)） | 外壳控件、导航、菜单命令图标 |
| 渐变 | 项目封面占位；E2 / E3 的生成主按钮（`accent_gradient()`）；E3 英雄元素与生成图形 | E0 表面、表格、普通按钮 |

强调色预算：任一屏幕上 `accent.default` 只能同时标记"一个实心主操作 + 当前选中 + 键盘焦点"。第二个需要强调的操作使用 Outline。

### 派生颜色

自定义配色的导入格式要求恰好提供 30 个令牌（`library/theme/src/registry.rs:192-195` 对缺失令牌返回 `PaletteError::MissingToken`），因此新增颜色一律在 `AppTheme::resolve` 之后由已有令牌派生，不进入配色文件。派生公式固定，自定义配色自动获得同一语义。

| 令牌 | 派生 | 用途 |
| --- | --- | --- |
| **NEW** `border.strong` | `border.default` 向 `text.muted` 混合 35% | 交互卡悬停描边、开关关态轨道描边、分段控件轨道描边 |
| **NEW** `border.hairline` | `text.primary` 取 Light 7% / Dark 8% 不透明度 | 同一表面内部的行分隔线、表头下线 |
| **NEW** `accent.glow` | `accent.default` 取 14% 不透明度 | 画布活动连线下的辉光、选中节点外光 |
| **NEW** `surface.scrim_soft` | `surface.scrim` 不透明度乘 0.6 | 命令面板、快速打开等非阻塞的居中浮层 |
| **NEW** `status.danger_surface` | `status.danger` 取 Light 10% / Dark 16% 不透明度 | 危险确认的图标容器、按住确认的填充 |
| **NEW** 分类色 `category(Category)` | 固定色相，饱和度与明度按明暗取值（下表） | 节点类型、素材类型 |

分类色（色相固定，与配色无关；Light 用 S 55% L 45%，Dark 用 S 60% L 68%）：

| `Category` | 色相 | 用于 |
| --- | ---: | --- |
| `Text` | 中性，取 `text.secondary` | 文本节点、文档 |
| `Language` | 245° 靛 | LLM 节点 |
| `Image` | 36° 琥珀 | 图像节点、图片素材 |
| `Video` | 345° 玫瑰 | 视频节点、视频素材 |
| `Audio` | 176° 青 | 音频节点、音频素材 |
| `Tool` | 275° 紫 | 工具、插件节点 |

分类色以 2 px 顶部色条和 14 px 图标出现，不作为面积底色。分类色本身不承载状态：运行中、失败等状态仍用状态点与 `status.*`。

### 渐变

GPUI 只提供线性渐变 `linear_gradient(angle, from, to)`（`gpui-pre-0.3.15/src/color.rs:865`），背景类型只有 Solid / LinearGradient / PatternSlash / Checkerboard（`color.rs:745-750`），没有径向渐变。设计语言中的渐变全部是两色线性渐变；需要"光晕"观感时用两层不同角度的低不透明度线性渐变叠加，或在自定义 `Element` 中用 `paint_path` 填充渐变（`window.rs:5252` 接受 `impl Into<Background>`）。

| 名称 | 定义 | 出现位置 |
| --- | --- | --- |
| **NEW** `AppTheme::cover_gradient(seed: u64)` | 由项目 ID 哈希选两个相邻色相（间隔 28°–44°），Light L 82%→72% S 45%，Dark L 30%→22% S 40%，角度 135° | 项目封面占位（[CoverArt](COMPONENTS.md#coverart)） |
| **NEW** `AppTheme::hero_wash()` | `accent.default` 8% → 透明，角度 160°；第二层 `category(Language)` 6% → 透明，角度 220° | 欢迎页、关于页品牌卡、AI 助手空状态（[BrandBackdrop](COMPONENTS.md#brandbackdrop)） |

## 字体

字族、字号与行高按 [设计规范 · 字体](DESIGN_SPEC.md#字体) 的角色表读取 `StyleTokens::typography(role, size)`。规则：

- 字重只用 400 / 500 / 600，不用 700。标题不用真粗体。
- 层级跨度相邻不超过两档：页标题 26 下面直接接 13 的副标题时，副标题用 `Navigation` 13/18 并配 `text.secondary`，不得用 12。
- 会变化的数字（进度百分比、计数、成本、时间戳、文件大小）使用 `Metadata` 或 `Code` 角色。这两个角色的 JetBrains Mono 本身是等宽字形，数字宽度一致，不抖动。
- 表格同一行只用一个字号；第一列用 500 字重表达主次，不放大字号。
- 路径、ID、快捷键、模型名中的技术标识用 `Code` / `Shortcut`。

新增角色：

| 角色 | 字体 | 字号 / 行高 | 字重 | 用途 |
| --- | --- | --- | --- | --- |
| **NEW** `TypographyRole::Display` | PingFang SC | 32 / 40 | 600 | 首页问候、欢迎页标题；每个界面最多一处 |
| **NEW** `TypographyRole::Body` | PingFang SC | 13 / 20 | 400 | 页面说明、空状态描述、卡片描述、表格单元格 |
| **NEW** `TypographyRole::Hero` | PingFang SC | 40 / 48 | 600 | 欢迎页与首次运行的主标题；只用于 E3，每屏最多一处，与 `Display` 不同屏 |

`Body` 13/20 填补 12/17 `Caption` 与 14/20 `Control` 之间的阅读层级，用于所有两行以上的说明文字。

## 材质与层级

层级由表面色、边框、投影和顶部内高光共同表达。投影读 `AppTheme::shadow(Elevation)`（`library/theme/src/app_theme.rs:71`）。

| 层级 | 表面 | 边框 | 投影 | 典型元素 |
| --- | --- | --- | --- | --- |
| L0 底 | `surface.canvas` | — | — | 窗口、页面空白、画布 |
| L1 面板 | `surface.panel` | 与相邻面板之间 `border.subtle` 分隔 | Precision 无；Tactile `Elevation::Panel` | 侧栏、顶栏、状态栏、AI 侧栏 |
| L2 卡片 | `surface.panel` | `border.default` | 静止无；交互卡悬停 `Elevation::Node` | 设置卡、项目卡、素材卡 |
| L2' 内嵌 | `surface.sunken` | 无 | — | 卡内表格、代码块、详情区、输入框 |
| L3 控件 | `surface.raised` | `border.default`（Precision） | `Elevation::Control` | Outline 按钮、分段选中项 |
| L4 浮层 | `surface.raised` | `border.default` | `Elevation::Popover` | 菜单、Popover、Tooltip 之外的弹出层、Toast |
| L5 模态 | `surface.raised` | `border.default` | **NEW** `Elevation::Overlay` | Dialog、AlertDialog、命令面板、Sheet |

规则：

- **卡中不再套带边框的卡**。卡片内部的表格、列表、详情区用 L2' 内嵌，或直接铺在卡面上用 `border.hairline` 分行。
- **深色模式的浮起表面必须有顶部内高光**。Precision 的 `highlight.offset_y` 为 0，`top_highlight()` 返回 `None`（`app_theme.rs:95-108`），导致深色菜单与弹窗边缘发糊。L4、L5 在 Dark 模式下无论风格都追加 1 px `effect.highlight` 内高光（**NEW** `AppTheme::floating_shadow(Elevation)`）。
- **每条边只画一次**：边框与投影不叠第二层半透明描边；表格行线由行组件统一绘制。
- 背板模糊：GPUI 0.3.15 的元素样式没有背板模糊字段（`gpui-pre-0.3.15/src/style.rs:180-330` 只有 `opacity`、`box_shadow`、`background` 等），只有窗口级 `WindowBackgroundAppearance::Blurred`（`platform.rs:3011`）。`material.backdrop_blur` 不被消费，Tactile 浮层一律实底 + 投影 + 内高光。

**NEW** `Elevation::Overlay` 取值：Precision 模糊 32、纵移 12、扩散 −8；Tactile 模糊 56、纵移 24、扩散 −12；颜色 `effect.shadow`。

## 圆角

圆角取 `style.radius.*`（[设计规范 · 几何](DESIGN_SPEC.md#几何间距和光影映射)），新增一档：

| 令牌 | Precision | Tactile | 用途 |
| --- | ---: | ---: | --- |
| **NEW** `radius.overlay` | 10 | 16 | Dialog、AlertDialog、命令面板、Sheet 的外框 |
| **NEW** `radius.card` | 8 | 14 | 项目卡、素材卡、设置卡、空状态容器 |

嵌套规则：内圆角 = max(0, 外圆角 − 内距)，取最接近的令牌档。例：`radius.overlay` 10 的弹窗内 12 px 内距的分区用 `radius.xs`；焦点环外扩 2 px 时圆角加 2。

## 间距节奏

- 所有间距取 4 px 网格：2、4、6、8、12、16、20、24、32、40、48。6 只用于标签与控件之间、图标与文字之间。
- 关系越近距离越小：标签与控件 6；字段之间 12；字段组之间 20；卡片之间 16；页面区块之间 28。
- 页面级尺寸统一为布局令牌（**NEW** `style.layout`），不在视图里写字面量：

| 令牌 | 值 | 用途 |
| --- | ---: | --- |
| `layout.page_padding_top` | 48 | 页面顶部内距（首页 56 由 `page_padding_top_hero` 提供） |
| `layout.page_padding_top_hero` | 56 | 首页 |
| `layout.page_padding_x` | 48 | 页面左右内距 |
| `layout.page_padding_bottom` | 40 | 页面底部内距 |
| `layout.section_gap` | 28 | 页面区块间距 |
| `layout.reading_width` | 720 | 阅读列：设置、表单页、白模预演 |
| `layout.wide_width` | 1080 | 宽列：项目、素材、插件、首页主列 |
| `layout.sidebar_width` | 232 | 导航侧栏默认宽 |
| `layout.sidebar_min_width` / `sidebar_max_width` | 180 / 320 | 拖拽调宽边界 |
| `layout.rail_width` | 52 | 侧栏折叠为图标栏时的宽度 |
| `layout.activity_width` | 300 | 首页右侧活动栏 |
| `layout.agent_panel_width` | 400 | AI 侧栏默认宽 |
| `layout.dialog_sm` / `dialog_md` / `dialog_lg` | 360 / 440 / 560 | 弹窗三档宽度 |
| `layout.overlay_edge_margin` | 24 | 浮层与窗口边缘的最小距离 |

## 图标

完整的图标与插画规范（来源、风格、尺寸、颜色、概念对照表、新增流程、品牌标记、生成图形）见 [图标与插画](ICONOGRAPHY.md)。要点：

- 图标集为 Lucide（`gpui_kit::component::IconName`），不混用其他风格。尺寸按 Size 表 `icon` 档 12/14/16/18；空状态 Page 档 32；品牌标记用 `logo_mark`（`crates/ui/src/assets.rs:124`）。
- 图标颜色跟随所在文字的前景色；只有分类图标和状态图标着色。
- 纯图标按钮是正方形，边长等于同档按钮高度，必须有可访问名称与 Tooltip。
- 一组菜单或列表中只要有一项带图标，整组都带图标；整组都没有图标时不预留图标列。
- 方向性图标（chevron、箭头）的旋转用 `Icon::rotate`（`gpui-component-0.12.0/src/icon.rs:233`），图标是 SVG，可做缩放与旋转（`gpui-pre-0.3.15/src/elements/svg.rs:69`）。

## 光标

按钮、复选框、开关、菜单项、标签页、可选列表行和卡片使用默认箭头；链接和行为类似链接的文字（`Link` 按钮、正文中的可点击文字）使用手形。可编辑文字用 I-beam，画布平移用抓取，调整分栏用对应的缩放光标，禁用控件保持箭头。依据为 `crates/AGENTS.md` 的组件设计规则第 3 条。

## 动效

### 动效令牌

动效令牌随风格变化：Precision 更快更直接，Tactile 稍长更柔和。令牌位于 **NEW** `style.motion`（`StyleTokens` 的新字段，见 [组件接口](COMPONENTS.md#新增主题令牌)），并投影到 gpui-component 的 `Theme::motion`。

| 令牌 | Precision | Tactile | 用途 |
| --- | ---: | ---: | --- |
| `motion.instant` | 0 ms | 0 ms | 菜单、Tooltip、Popover 出现；键盘高亮移动；悬停与按下覆层 |
| `motion.fast` | 100 ms | 120 ms | 浮层与 Toast 退场；焦点环淡入；图标替换；减弱动效下的淡入淡出上限 |
| `motion.normal` | 160 ms | 200 ms | 开关拇指、分段指示器、选中底色、弹窗入场、状态色过渡 |
| `motion.emphasis` | 240 ms | 280 ms | 内容换位、容器高度变化、展开收起、多状态按钮宽度 |
| `motion.slow` | 300 ms | 340 ms | 侧栏折叠、Sheet 滑入、素材卡到预览的共享元素 |
| `motion.hold` | 1000 ms | 1000 ms | 按住确认的填充时长 |
| `motion.confirm_hold` | 1600 ms | 1600 ms | 完成态（勾选）停留时长 |
| `motion.stagger_step` | 24 ms | 30 ms | 错峰间隔 |
| `motion.stagger_max_items` | 8 | 8 | 参与错峰的最多项数，其余与第 8 项同时出现 |
| `motion.distance_short` | 4 px | 4 px | 弹窗入场位移、Toast 位移 |
| `motion.distance_medium` | 8 px | 8 px | 内容换位位移、首次绘制揭示位移 |

缓动曲线（两种风格相同，形状与 gpui-component 默认的三条曲线一致，`gpui-component-0.12.0/src/theme/motion.rs:31-36`）：

| 令牌 | cubic-bezier | 用途 |
| --- | --- | --- |
| `motion.easing_enter` | (0.16, 1, 0.3, 1) | 入场、展开：快速到位，缓慢停稳 |
| `motion.easing_exit` | (0.4, 0, 1, 1) | 退场、收起 |
| `motion.easing_move` | (0.2, 0, 0, 1) | 位置与尺寸在两个稳定状态之间移动 |
| 线性 | — | 只用于加载旋转和匀速进度 |

弹簧（`gpui_kit::base::Spring`，`gpui-base-0.12.0/src/motion.rs:563`）：

| 令牌 | 参数 | 用途 |
| --- | --- | --- |
| `motion.spring_control` | response = `motion.normal`，临界阻尼 | 开关拇指、复选框勾选、按住确认回退 |
| `motion.spring_move` | response = `motion.slow`，阻尼 0.85 | 进度值趋近、分段指示器、可被打断的位置变化 |

阻尼 0.85 的过冲约 0.6%，视觉上不可见。除此之外**不允许过冲**：弹跳、回弹、橡皮筋都不属于本语言。

时长原则：

- 输入的直接反馈（悬停、按下、键盘高亮、菜单出现）为 `motion.instant`。
- 退场比入场短：浮层入场 `motion.normal`，退场 `motion.fast`。
- 任何常规转场不超过 `motion.slow`；不可跳过的转场不得超过 350 ms。
- 动画进行中不禁用输入；新的同源输入从当前采样值继续，不从旧端点重启。GPUI 的 `transition` 从目标变化瞬间的采样值继续（`gpui-base-0.12.0/src/motion.rs:360-366`），`spring` 保留速度（`motion.rs:563`），满足这一条。
- 空闲时零帧：除运行中的进度与加载指示外没有循环动画；窗口失焦时循环动画停止（`crates/ui/AGENTS.md` "No idle redraw loops"）。

### 减弱动效

系统"减弱动态效果"由 gpui-base 在初始化时读入 `App::reduce_motion`：macOS 读 `NSWorkspace.accessibilityDisplayShouldReduceMotion`，Windows 读 `SPI_GETCLIENTAREAANIMATION`，Linux 通过 XDG portal 并持续跟随变化；macOS 与 Windows 只在调用 `apply_system_reduce_motion` 时读取（`gpui-base-0.12.0/src/reduce_motion.rs:1-30`、`:68`、`:156-165`）。应用在窗口重新激活时调用一次 `apply_system_reduce_motion`，使 macOS / Windows 的设置变化在下次激活时生效。

减弱动效的处方是**替换，不是删除**：

| 通道 | 正常 | 减弱动效 | GPUI 机制 |
| --- | --- | --- | --- |
| 位移、尺寸、宽高、旋转 | 按令牌 | 立即到位 | `Transition` 默认 `ReducedMotion::Finish`（`gpui-base-0.12.0/src/motion.rs:108-111`） |
| 不透明度（内容换位、浮层、Toast、图标替换） | 按令牌 | 保留，时长取 min(原时长, `motion.fast`) | `Transition::reduced_motion(ReducedMotion::Continue)`（`motion.rs:113`、`:139-148`） |
| `with_animation` 关键帧 | 按令牌 | 一次性动画显示终态，循环动画显示首帧，不排帧 | `gpui-pre-0.3.15/src/elements/animation.rs:92`、`:433-440` |
| `Presence` 出入场（Kit Dialog） | 淡入 + 位移 | 立即出现与消失 | `motion/presence.rs`；Kit Dialog 在减弱动效下直接显示终态（`gpui-component-0.12.0/src/dialog/dialog.rs:594-613`） |
| 弹簧 | 按令牌 | 立即到位 | `animation.rs:326-331`、`gpui-base-0.12.0/src/motion.rs:770` |
| 循环指示（加载、思考） | 旋转 / 脉冲 | 静止图标 + 文字（"加载中…"、"思考中…"） | `MotionPolicy::allows_ambient()`（`crates/ui/src/motion.rs:34`） |

状态变化本身在同一帧完成并可见；减弱动效只改变过渡方式，不推迟结果。

### GPUI 可行性边界

所有动效模式只使用下表"可用"一栏的能力。

| 能力 | 结论 | 依据 |
| --- | --- | --- |
| 元素级缩放、旋转 | **不可用**。`Style` 没有 transform 字段，只有 `opacity` | `gpui-pre-0.3.15/src/style.rs:180-330`（`opacity` 在 `:302`） |
| SVG / 图标缩放旋转 | 可用 | `Icon::transform`、`Icon::rotate`（`gpui-component-0.12.0/src/icon.rs:221,233`）；`Svg::with_transformation`（`gpui-pre-0.3.15/src/elements/svg.rs:69`） |
| 线性渐变 | 可用 | `linear_gradient`（`color.rs:865`） |
| 径向渐变 | **不可用** | `BackgroundTag`（`color.rs:745-750`） |
| 悬停 / 按下样式 | 可用，但为**离散**样式，没有过渡；同一元素只能设置一次 `hover` | `div.rs:866-871`（`debug_assert!("hover style already set")`）、`div.rs:1608` |
| 悬停布尔监听 | 可用 | `on_hover`（`div.rs:699`） |
| 鼠标位置跟踪 | 可用，每次移动都需重绘所在视图 | `on_mouse_move`（`div.rs:303`）、`Window::mouse_position`（`window.rs:3793`） |
| 数值过渡（可打断、可反向）、弹簧、关键帧、出入场、错峰 | 可用 | `transition`（`gpui-base-0.12.0/src/motion.rs:368`）、`spring`（`:563`）、`animate_keyframes`（`:516`）、`Presence`（`motion/presence.rs:28`）、`Stagger`（`motion/stagger.rs:12`） |
| 颜色插值 | 可用，但逐通道 HSLA 线性插值，只适合近灰阶 | `gpui-base-0.12.0/src/animation.rs:127-138` |
| Kit 弹窗入场 | `DialogEntrance::{SlideDown, Fade, FadeSlide, None}`，位移取 `motion.distance_short` | `gpui-component-0.12.0/src/dialog/entrance.rs:14-26`、`dialog.rs:724-730` |
| Kit 侧栏折叠 | 内置 200 ms `ease_in_out_cubic` 裁切宽度过渡，时长为 Kit 常量，不读主题 | `gpui-component-0.12.0/src/sidebar/mod.rs:30`、`:555-570` |
| Kit 菜单、Popover | 无出入场动画，打开与关闭都是即时的 | Kit 中使用 `transition` / `Presence` 的文件只有 dialog、root、grid_layout、resizable、input/group、progress、message_scroller、attachment |
| Kit 动效令牌 | `Theme::motion: MotionTokens`，字段公开但结构体 `#[non_exhaustive]`，只能修改默认值的字段 | `gpui-component-0.12.0/src/theme/motion.rs:7-21`、`theme/mod.rs:228` |

由此得到四条替代规则：

1. **按压反馈不缩放**。按下用 `state.pressed` 覆层（离散 `active` 样式），Tactile 下同时去掉 `Elevation::Control` 投影，形成"压下去"的观感；需要强调时缩放按钮内的图标（SVG），不缩放按钮本身。
2. **悬停即时，状态渐变**。悬停、按下覆层用离散 `hover` / `active`，即时出现，这与 macOS 原生控件一致；由应用状态驱动的变化（选中、开关、勾选、启用、保存状态）用 `transition` 对一个 0–1 的 `f32` 混合系数插值，再由系数合成颜色。不直接插值两个有色相差的 `Hsla`。
3. **不做光标聚光**。跟随鼠标的径向光斑需要径向渐变和每次指针移动的整视图重绘，两者都不满足。替代为卡片悬停时描边换为 `border.strong` 并加 `Elevation::Node` 投影（离散、即时）。
4. **展开收起优先动不透明度，再动高度**。高度插值会触发每帧布局（`gpui-base-0.12.0/src/animation.rs:160-245` 的 `EffectTransition` 通过改样式重排），只用于单个容器，不用于列表中逐行展开。

### 动效模式

下表定义可复用的动效模式及参数。每个模式在哪些界面使用由 [交互规范 · 动效落点](UX_GUIDELINES.md#动效落点) 规定。

| 模式 | 参数 | 减弱动效 |
| --- | --- | --- |
| **浮层出入** | 菜单、Popover、Tooltip：即时出现，即时消失（Kit 行为）。Dialog：`DialogEntrance::FadeSlide`，入场 `motion.normal` + `easing_enter`，位移 `distance_short`；退场 `motion.fast`。命令面板：即时出现，退场 `motion.fast` 淡出。 | 即时 |
| **状态色过渡** | 选中底色、开关轨道、启用→禁用：混合系数 `motion.normal` + `easing_move` | 即时 |
| **滑动指示器** | 分段控件、导航选中底块、Underline Tab 下划线：等宽项时指示器横向位置 `spring_move`；非等宽项时即时切换 | 即时 |
| **内容换位**（操作区不动） | 旧内容 `motion.fast` 淡出并沿方向移 `distance_medium`；新内容自反向 `distance_medium` 淡入，`motion.normal` + `easing_enter`；容器高度 `motion.emphasis` + `easing_move`；底部操作行不参与动画。进入详情向左移入，返回向右；同级标签切换只交叉淡入。 | `motion.fast` 交叉淡入，高度立即到位 |
| **展开收起** | chevron 旋转 90°，`motion.normal`；内容不透明度 `motion.normal`；容器高度 `motion.emphasis` | 不透明度保留，旋转与高度立即到位 |
| **共享元素** | 同一窗口、同一实体、同一视图内：源矩形到目标矩形 `Bounds` 过渡 `motion.slow` + `easing_move`，周边内容 `motion.fast` 交叉淡入，遮罩同步淡入。跨实体或跨视图只做交叉淡入。 | `motion.fast` 交叉淡入 |
| **多状态按钮** | 空闲 → 进行中 → 完成 / 失败，同一按钮。宽度 `motion.emphasis` + `easing_move`；标签 `motion.fast` 淡出；进行中显示 14 px 环形进度；完成显示勾选，保持 `motion.confirm_hold` 后复位；进行中再次点击即取消。 | 宽度与内容立即替换 |
| **分段进度** | N 段等宽，段高 4、间距 2、圆角 2；完成段 `accent.default`、未开始 `state.pressed`、当前段按实际进度填充，值用 `spring_move` 趋近；阶段名 `Caption`，计数 `Metadata`；失败段 `status.danger` 并在下方给出下一步。 | 立即到位 |
| **按住确认** | 按住期间填充层自左向右铺满，`motion.hold`、线性；松手提前则 `spring_control` 回退到 0；完成后按钮变为勾选态 `motion.confirm_hold` 并触发动作；空格 / 回车长按等效；Esc、失焦、窗口失焦视为松手。不缩放、不抖动。 | 无填充动画，按住满 `motion.hold` 后直接完成；进度以文字百分比显示 |
| **图标确认** | 复制、导出、保存等结果不可见的动作：图标 `motion.fast` 缩到 0.6 并淡出，勾选图标自 0.6 放大淡入；保持 `motion.confirm_hold` 后换回。 | 图标直接替换 |
| **输入拒绝** | 只用于用户输入被拒（密钥格式、测试连接失败）：字段描边变 `status.danger`，错误文字出现在字段下方，字段横向抖动 0 → −6 → 5 → −3 → 0 px，`motion.emphasis` × 1.5，关键帧。错误文字是主通道。 | 不抖动 |
| **首次揭示** | 只用于首页首次绘制：区块自下方 `distance_medium` 淡入，`motion.normal` + `easing_enter`，按 `stagger_step` 错峰，最多 `stagger_max_items` 项；窗口本次会话已显示过首页则跳过。 | 跳过 |
| **加载与思考** | Spinner 16 / 24 匀速旋转；AI 思考三点脉冲周期 1200 ms；任务结束立即移除；窗口失焦停止。 | 静止图标 + 文字 |
| **活动连线** | 活动连线下方同路径 8 px `accent.glow` 描边，静态；运行开始时沿连线走一次亮点，`motion.emphasis`，不循环。 | 无亮点，辉光保留 |
| **主题切换** | 切换配色、风格或明暗时即时生效，不做整窗交叉淡化（整窗重绘两份快照不可行且无必要）。 | 即时 |
| **生成揭示** | 生成结果就绪时，占位层（Shimmer 或进度）`motion.fast` 淡出，结果图像 `motion.slow` + `easing_enter` 淡入；用户正在看该结果时追加辉光级庆祝。 | `motion.fast` 交叉淡入，无辉光 |
| **庆祝** | 见 [庆祝](#庆祝)。 | 只保留辉光不透明度 |

被拒绝的模式：元素缩放的按压回弹、3D 倾斜、磁吸按钮、自定义光标、平滑滚动劫持、返回顶部浮动按钮、滚动揭示（首页首次绘制除外）、空闲时的流动虚线和呼吸光、触摸手势类控件（滑动确认、下拉刷新、径向菜单）、全屏彩带与提示音。
拒绝理由是它们违反"动效解释变化"或"空闲零帧"，或在 GPUI 中需要不存在的元素变换。

## 已决定

| # | 问题 | 决定 | 落地 |
| --- | --- | --- | --- |
| 1 | 按钮光标 | 按钮、菜单项、可选行、卡片用箭头；只有链接与类链接文字用手形（`crates/AGENTS.md`） | 删除 `crates/ui/src/design.rs` 的 `clickable` 手形光标；`ui_snapshot` 的 `hover-primary-button` 报告由 `PointingHand` 变为 `Arrow` |
| 8 | 删除确认 | 可撤销的删除（节点、素材、会话）用按住确认 + 撤销 Toast；不可撤销的删除用 AlertDialog | [HoldToConfirmButton](COMPONENTS.md#holdtoconfirmbutton)、[通用模式 · 撤销与重做](PATTERNS.md#撤销与重做)；按住确认的标签与 AlertDialog 一样写明对象与范围（`crates/ui/AGENTS.md`） |
| 11 | 应用代码的主题读取 | 应用与共享组件只读 `AppTheme`；`cx.theme()` 只由 Kit 组件内部读取 | 实施时修订 `crates/AGENTS.md` 组件设计第 4 条，作为第三阶段的独立任务；在此之前新代码已按本决定书写 |

## 待定问题

以下选择会改变现有外观或行为，由产品所有者确认。本文与关联文档按"建议"一列书写。编号沿用，已决定的条目移到上一节。

| # | 问题 | 选项 | 建议 |
| --- | --- | --- | --- |
| 2 | 禁用按钮外观 | A. 去掉共享层额外叠加的 45% 不透明度，只用 Kit 的禁用样式（主按钮底色降到 15%、文字 `muted_foreground` 50%，`gpui-component-0.12.0/src/button/button.rs:1396-1420`）；B. 保持整体 45% 不透明度 | A。当前两者叠加（`crates/ui/src/design.rs:38`），深色下禁用主按钮几乎不可见 |
| 3 | 分类色 | A. 新增六个固定色相的分类色用于节点与素材类型；B. 保持全中性 | A。画布的类型可读性和色彩层次依赖它 |
| 4 | 深色非活动连线 | A. 不改配色，非活动连线绘制时取 `canvas.edge` 70% 不透明度；B. 修改三套 Dark 配色的 `canvas.edge` 值；C. 不变 | A。不改配色文件与 Figma 对应关系 |
| 5 | 新增字体角色 `Display` 32/40 与 `Body` 13/20 | 接受 / 不接受 | 接受 |
| 6 | 弹窗圆角 `radius.overlay` 10 / 16、卡片 `radius.card` 8 / 14 | 接受 / 保持 `radius.lg` 6 / 14 | 接受；Precision 下 392 宽弹窗与 24 高按钮同为 6 的圆角缺少层级 |
| 7 | 应用内"减弱动态效果"开关 | A. 外观页提供"跟随系统 / 开 / 关"，调用 `set_reduce_motion_preference`（`gpui-base-0.12.0/src/reduce_motion.rs:111`）；B. 只跟随系统 | A |
| 9 | 弹窗纵向定位 | A. 所有 Dialog / AlertDialog 顶边位于视口高 15%（最小 48）；B. 全部垂直居中；C. 保持 Kit 默认 10% | A |
| 10 | 侧栏折叠形态 | A. 折叠为 52 宽图标栏；B. 完全隐藏 | A |
| 12 | 窗口最小尺寸 | A. 最小 960 × 700；B. 保持代码现值 960 × 600（`crates/ui/src/ui.rs:128`、`shell/menu_and_window.rs:106-107`） | A。[页面布局](LAYOUT.md#窗口尺寸) 以 960 × 700 为设计下限，并给出高度不足 760 时的紧凑规则；选 B 时紧凑规则同样覆盖 600–700 |
| 13 | 应用内视频播放 | A. 引入视频解码依赖，应用内显示封面帧、悬停预览帧并播放；B. 应用内显示封面帧与元数据，播放交给系统播放器；C. 维持现状（`home/asset_viewer.rs:505` 只提供"在访达中显示"） | 先 B 后 A。仓库没有任何视频解码依赖；macOS 可用 `surface()` 零拷贝显示 `CVPixelBuffer`（`gpui-pre-0.3.15/src/elements/surface.rs:13-17`、`:36`），其他平台需逐帧转 `RenderImage`。[媒体呈现 · 视频](MEDIA.md#视频) 按 A 的最终形态书写，并标出 B 阶段的子集 |
| 14 | 应用内音频播放 | A. 引入音频解码与输出依赖，提供波形、迷你播放器与跨页播放；B. 交给系统播放器 | A。音频节点与音频素材需要试听；仓库目前没有音频输出依赖 |
| 15 | 粒子级庆祝 | A. 允许，限首个项目与首次生成；B. 只用辉光级 | A。见 [庆祝](#庆祝) |
| 16 | `Hero` 字体角色 40/48 | 接受 / 不接受（E3 只用 `Display`） | 接受 |
| 17 | 多窗口 | A. 单主窗口（现状：`shell/single_instance.rs` 把第二次启动转给已运行实例），媒体查看器为窗口内浮层；B. 允许把媒体查看器或第二个项目开在独立窗口 | A。见 [通用模式 · 多窗口](PATTERNS.md#多窗口) |
| 18 | 后台任务的集中入口 | A. 状态栏"任务"入口 + 任务 Popover，不做通知中心；B. 完整通知中心 | A。见 [通用模式 · 长任务与队列](PATTERNS.md#长任务与队列) |
