# Openflow 图标与插画

本文规定图标的来源、风格、尺寸、颜色与状态、使用方式、概念与图标的对应、类型与状态图标、图标动效、新增图标的流程与品牌标记用法，以及插画（生成图形）的使用场景、风格、尺寸与禁忌。表现力分级见 [设计语言 · 表现力分级](DESIGN_LANGUAGE.md#表现力分级)，组件接口见 [组件接口](COMPONENTS.md)，按场景查找见 [设计文档索引](README.md)。

## 图标的来源与渲染

| 项 | 现状 | 依据 |
| --- | --- | --- |
| 图标集 | Lucide，经 gpui-kit 打包。Kit 默认集 106 个（`gpui-kit-assets-0.12.0/default-icons.txt`），完整 Lucide 集 1830 个随包附带（`assets/icons/`），许可证 ISC（`LICENSE-LUCIDE`） | — |
| 额外图标 | 默认集之外用到的图标列在 `icon_assets!` 宏的 `ExtraIcons` 中，编译进应用 | `crates/ui/src/assets.rs:8-34` |
| 查找顺序 | 品牌标记 PNG → `ExtraIcons` → Kit 默认集 | `assets.rs:84-93` |
| 引用方式 | `IconName::Xxx`，`Icon::new(...)`；Kit 尺寸 XSmall 12、Small 14、Medium 16、Large 24 | `gpui-component-0.12.0/src/icon.rs:261-265` |
| 渲染 | `svg()` 把 SVG 栅格化为**单色蒙版**，用元素的 `text_color` 着色 | `gpui-pre-0.3.15/src/elements/svg.rs:178-220`；`window.rs:5383` `MonochromeSprite` |
| 变换 | `Icon::rotate`、`Icon::transform`，可做旋转、缩放、带时间的变换 | `icon.rs:221`、`:233`；`svg.rs:69` |
| 品牌标记 | PNG，24 / 32 / 48 / 64 / 128 五档，浅色与深色两套，按显示尺寸与缩放因子选档 | `assets.rs:36-79`、`logo_mark_path` `:106`、`logo_mark` `:124` |

推论：图标只能是单色，颜色完全由主题令牌决定；SVG 文件里的颜色、渐变不会生效。多色图形要么分层叠放多个单色 `svg()`，要么用 `img()` 显示（颜色固定在文件里，不随主题变化，`window.rs:5466` `PolychromeSprite`），要么在代码里用 `paint_path` 绘制。

## 风格

| 项 | 规则 |
| --- | --- |
| 图标集 | 只用 Lucide；不混入其他图标集、不使用 emoji 充当图标 |
| 形式 | 描边，不填充；`fill="none"`、`stroke="currentColor"` |
| 线宽 | 24 网格上 2 px（Lucide 原值），按尺寸等比缩放：12 → 1 px，16 → 1.33 px，18 → 1.5 px |
| 端点与转角 | 圆头、圆角（`stroke-linecap="round"`、`stroke-linejoin="round"`） |
| 网格与留白 | 24 × 24 视框，内容落在 2–22 的活动区；圆形主体直径 20，方形主体 18 |
| 光学尺寸 | 渲染尺寸 ≥ 24 时线宽显得过重：空状态 32 图标使用线宽 1.5 的专用副本（见 [新增图标](#新增图标)），使渲染线宽约 2 px |
| 像素对齐 | 首选 12、16、24（与 24 网格成整数或半数比例）；14、18 用于 Size 表规定的位置（`DESIGN_SPEC.md` `*/icon` 12/14/16/18）。2× 屏不需要额外处理；1× 屏上 14 与 18 可能出现半像素边缘，可接受 |
| 选中态 | 不换填充版本：Lucide 没有成套的填充图标，选中用颜色与底色表达 |

## 尺寸与间距

| 场景 | 尺寸 | 图标与文字间距 | 对齐 |
| --- | ---: | ---: | --- |
| 菜单项 | 14 | 8 | 图标列 14 宽，整组对齐 |
| 按钮（sm / md） | 14 / 16 | 6 | 图标在前；"下拉"chevron 在后，12 |
| 工具栏图标按钮 | 16 | — | 正方形按钮，边长 = 按钮高 |
| 侧栏导航项 | 16 | 10 | 图标列 16 宽，状态点放在图标列内 |
| 折叠图标栏 | 18 | — | 52 宽栏内水平居中 |
| 标签页（Tab） | 14 | 6 | — |
| 列表行、文件树 | 14（Small）/ 16（Medium） | 8 | 图标列宽度固定 |
| 表格状态列 | 12 | 6 | — |
| Toast、InlineAlert 状态图标 | 16 | 10 | 与第一行文字居中 |
| 空状态（页面级） | 32，放在 64 圆形 `accent.subtle` 容器中 | — | — |
| 区域内空状态 | 16 | 8 | 与说明文字同行 |
| 画布节点头 | 14，分类色 | 6 | — |
| 素材类型角标 | 12，放在 20 × 20 `radius.xs` 中性底 | — | 卡片图区左下，距边 6 |
| 状态点 | 6 / 8（非图标） | 6 | — |

- 图标与文字在行盒内垂直居中，不按基线对齐；不做逐个图标的光学偏移。
- 同组控件中图标尺寸一致；一行里只出现一种图标尺寸。

## 颜色与状态

| 状态 | 颜色 |
| --- | --- |
| 默认（与文字同在） | 与相邻文字同色 |
| 默认（独立的 Ghost 图标按钮） | `text.secondary` |
| 悬停 | `text.primary`（底色变化见 [交互规范 · 交互状态](UX_GUIDELINES.md#交互状态)） |
| 按下 | `text.primary` |
| 选中 / 当前 | `accent.text` |
| 禁用 | Kit 禁用样式（`muted_foreground`） |
| 危险操作 | `status.danger`（只在菜单中的"删除"项与 Danger 按钮里） |
| 主按钮内 | 主按钮前景色 |
| 状态图标 | 对应 `status.*` |

分类色只用于表示**内容类型**的图标：画布节点头、添加节点菜单中的类型图标、素材类型角标、生成结果的来源标记、首页快速开始卡的类型图标。导航、菜单命令、工具栏、文件树中的图标不使用分类色。

## 使用方式

| 形式 | 何时 | 规则 |
| --- | --- | --- |
| 仅图标 | 工具栏、浮动工具条、行尾操作、空间紧张的常用命令 | 必须有可访问名称与 Tooltip（Tooltip 写名称与快捷键）；图标必须是下表中的标准隐喻 |
| 图标 + 文字 | 导航项、主要按钮、菜单项、Tab | 文字是主体，图标辅助识别；一组中要么都有图标、要么都没有（[设计语言 · 图标](DESIGN_LANGUAGE.md#图标)） |
| 仅文字 | Dialog 按钮、表单操作、确认、链接 | Dialog 页脚按钮不加图标 |

## 概念与图标

一个概念只对应一个图标，全应用一致。"现状"列标出与目标不一致的用法，由第三阶段统一。

| 概念 | 图标 | 现状不一致处 |
| --- | --- | --- |
| 首页 | `House` | — |
| 项目 | `Folder` | — |
| 文件夹（文件树、素材） | `Folder` / 展开时 `FolderOpen` | — |
| 画布 | `Workflow` | — |
| 文档 | `FileText` | — |
| 素材库、素材集合 | `Images` | 设置"媒体模型"分区也用了 `Images`（`shell/root.rs:86`），改为 `Clapperboard` |
| 图片（类型） | `Image` | — |
| 视频（类型） | `Film` | 现用 `Play`（`home/assets.rs:169`、`canvas/nodes.rs:30`），与"播放 / 运行"动作冲突 |
| 音频（类型） | `AudioLines` | 现用 `Mic`（`home/assets.rs:170`、`canvas/nodes.rs:31`）；`Mic` 只表示语音输入 |
| 3D / 场景 / 白模预演 | `Box` | — |
| 分组 | `Frame` | — |
| AI 助手 | `Bot` | — |
| 模型（文本模型、模型选择器、LLM 节点） | `Cpu` | 设置"文本模型"分区（`shell/root.rs:85`）与 LLM 节点（`canvas/nodes.rs:28`）用 `Bot`，与 AI 助手混淆 |
| 生成 | `Sparkles` | — |
| 思考 | `Brain` | — |
| 插件 | `Puzzle` | — |
| 连接器 / 断开 | `Plug` / `Unplug` | — |
| 设置 / 通用设置 | `Settings` / `Settings2` | — |
| 运行、播放 | `Play` | — |
| 停止 | `Square` | — |
| 暂停 | `Pause` | — |
| 新建 / 添加 | `Plus` | — |
| 删除 | `Trash` | 节点卡用 `Delete`（`canvas/node_card.rs:403`），Lucide 的 `delete` 是退格键形状 |
| 关闭、移除 | `Close` | `workspace/workspace.rs:782`、`:880` 用 `X` |
| 更多 | `Ellipsis` | — |
| 搜索 | `Search` | — |
| 撤销 / 重做 | `Undo2` / `Redo2` | — |
| 重试、刷新 | `RefreshCw` | — |
| 复制 | `Copy`，确认后 `Check` | — |
| 附件 | `Paperclip` | — |
| 分享 | `Share2` | — |
| 在访达中显示 | `FolderOpen` | — |
| 终端、开发者 | `SquareTerminal` | — |
| 日志 | `Logs` | — |
| 外观 | `Palette` | — |

概念到图标的映射集中在一个模块（**NEW** `crate::design::icons`，[组件接口](COMPONENTS.md#concepticon)），取代分散的 `asset_type_icon`（`home/assets.rs:165`）、`NodeKind::icon`（`canvas/nodes.rs:25`）、`SettingsSection::icon`（`shell/root.rs:82`）。

## 类型、文件与状态图标

| 类型（`crates/app/src/contracts.rs:2023-2030`） | 图标 | 分类色 |
| --- | --- | --- |
| `Directory` | `Folder` | 无 |
| `Image` | `Image` | `Image` |
| `Video` | `Film` | `Video` |
| `Audio` | `AudioLines` | `Audio` |
| `Document` | `FileText` | `Text` |
| `Model3d` | `Box` | 无 |
| `Other` | `File` | 无 |

- 扩展名徽标：不支持预览的文件在类型图标旁显示扩展名，`Metadata` 大写，`surface.sunken` 底，高 16，见 [媒体呈现 · 异常状态](MEDIA.md#异常状态)。

| 状态 | 图标 | 颜色 |
| --- | --- | --- |
| 成功 | `CircleCheck` | `status.success` |
| 警告、已过期、已中断 | `TriangleAlert` | `status.warning` |
| 错误、失败 | `CircleAlert` | `status.danger` |
| 信息 | `Info` | `status.info` |
| 已取消 | `Ban` | `text.muted` |
| 进行中 | `LoaderCircle`（旋转） | `text.secondary` |

状态图标旁必须有文字或 Tooltip；颜色不是唯一的信息通道。

## 图标动效

| 动效 | 实现 | 减弱动效 |
| --- | --- | --- |
| chevron 展开 | `Icon::rotate` 0 → 90°，`motion.normal` | 立即到位 |
| 加载 | `LoaderCircle` 匀速旋转，周期 800 ms；任务结束即移除 | 静止图标 + 文字 |
| 图标确认（复制 → 勾） | 旧图标缩到 0.6 并淡出，新图标自 0.6 放大淡入（`svg.rs:69` 的带时间变换）；[设计语言 · 动效模式](DESIGN_LANGUAGE.md#动效模式) | 直接替换 |
| 状态切换（播放 ↔ 暂停、展开 ↔ 收起） | 两个图标交叉淡入，`motion.fast` | 直接替换 |

不做路径变形（一个图标的笔画变成另一个图标）：GPUI 的 SVG 是预栅格化的蒙版，路径不能插值。

## 新增图标

1. 先在完整 Lucide 集（`gpui-kit-assets-0.12.0/assets/icons/`）中按概念查找；找到后把名称加入 `ExtraIcons`（`crates/ui/src/assets.rs:8-34`），按字母序。
2. 先查 [概念与图标](#概念与图标)：已有概念不得另选图标；新概念补充到该表。
3. Lucide 没有时才自绘：24 × 24 视框、2 px 描边、圆头圆角、`fill="none"`、`stroke="currentColor"`，内容在 2–22 活动区；与相邻的 Lucide 图标并排比对视觉重量。
4. 自绘文件命名为 kebab-case（`node-bypass.svg`），放在 `resources/icons/ui/`，在 `AppAssets::load`（`assets.rs:84-93`）增加一条查找；许可证随项目。
5. 清理：只保留 `path`、`circle`、`rect`、`line`、`polyline`；去掉 `id`、`class`、`style`、`transform`、编辑器元数据、内嵌位图与颜色值；坐标保留至多两位小数。
6. 大尺寸副本：空状态的 32 图标若需要，按同名加 `-lg` 后缀（`sparkles-lg.svg`），线宽改为 1.5，其余不变；通过 `Icon::path`（`icon.rs:175`）引用。

## 品牌标记

| 项 | 规则 |
| --- | --- |
| 出现位置 | 侧栏品牌行、欢迎页、关于页品牌卡、AI 助手身份标识、应用图标；不出现在工具栏、菜单、Dialog 中 |
| 文件 | 只用 `logo_mark`（`assets.rs:124`）按显示尺寸与缩放因子选档，深色模式自动用深色版本 |
| 最小尺寸 | 16 |
| 留白 | 四周至少为标记尺寸的 25% |
| 禁止 | 重新着色、拉伸、加投影或描边、放在比 `hero_wash()` 更花的背景上、与文字拼成新的字标 |
| 第三方标志 | 模型供应商、连接器的标志按其原色显示，16 或 20，放在中性底上；不与 Openflow 标记并排 |

## 插画

Openflow 的插画就是 **生成图形**：在代码中由种子与主题令牌绘制的抽象构图（[设计语言 · 生成图形](DESIGN_LANGUAGE.md#生成图形)）。不使用位图插画、不使用具象人物或吉祥物。

### 为什么是程序生成

| 方式 | 换主题 | 明暗 | GPUI 可行性 | 结论 |
| --- | --- | --- | --- | --- |
| 位图（PNG） | 否 | 需两套文件 | `img()` | 不用 |
| 多色 SVG 文件 | 否，颜色固定在文件里 | 需两套文件 | `img()` 以彩色位图显示（`window.rs:5466`） | 不用 |
| 单色 SVG 分层 | 是，每层取一个令牌色 | 是 | 多个 `svg()` 叠放，各自 `text_color` | 只用于 32 图标容器之类的小构图 |
| 代码生成 | 是 | 是 | `canvas()` + `PathBuilder` + `paint_path` 接受渐变（`path_builder.rs:185`、`:196`；`window.rs:5252`） | 采用 |

### 风格

| 项 | 规则 |
| --- | --- |
| 题材 | 抽象：一个大圆盘、一到两条丝带、一小片点阵；不画具体物件、人物、界面截图 |
| 颜色 | `cover_gradient(seed)` 的色相对 + 一个 `category()` 色，不透明度 18%–35%，叠在中性底或 `surface.sunken` 上；全部由令牌求值，随配色与明暗变化 |
| 渐变 | 每个形状至多一个两色线性渐变；不用径向渐变（GPUI 没有，`color.rs:745-750`） |
| 线条 | 可选一条轮廓线：1.5 px，`text.primary` 12% 不透明度 |
| 质感 | 只有点阵；不做噪点、颗粒、模糊 |
| 细节 | 3–5 个形状；没有小于构图宽度 4% 的细节 |
| 构图 | 主体偏向三分线，留白 30%–40%；不居中对称；不含文字 |
| 动态 | 静态；不在空闲时动 |
| 色调 | **NEW** `ArtTone::{Vivid, Soft, Muted}`：Vivid（E3）不透明度取上限；Soft（E1）取下限；Muted（全页错误）去掉分类色，只用 `text.muted` 色相 |

### 出现位置与尺寸

| 场景 | 色调 | 尺寸 | 例子 |
| --- | --- | --- | --- |
| 欢迎页、首次运行首步 | Vivid | 右侧半屏或整页背景 | `welcome` |
| 空项目画布 | Vivid | 240 × 180 | 新建项目后的空画布 |
| 页面级空状态（E1 以上） | Soft | 160 × 120 | 空素材库、项目列表为空、插件列表为空 |
| 项目封面占位 | Soft | 卡片封面区 | 项目卡 CoverArt |
| 生成排队占位 | Soft，再降到 50% 不透明度 | 生成框 | [媒体呈现 · AI 生成状态](MEDIA.md#ai-生成状态) |
| 全页错误 | Muted | 120 × 90 | 项目无法打开、插件在此构建不可用 |
| 关于页品牌卡 | — | — | BrandBackdrop + 品牌标记，不叠生成图形 |
| 庆祝 | — | — | 粒子，不是插画（[设计语言 · 庆祝](DESIGN_LANGUAGE.md#庆祝)） |

### 不出现的位置

E0 表面（设置页、Dialog、菜单、表单、表格、日志、命令面板）；Toast 与 InlineAlert；区域内空状态（只用图标）；AI 对话流中；与真实媒体同处一个网格时比真实缩略图更醒目；用户内容之上。

### 每屏数量

每屏最多一个插画；插画计入表现元素预算（[设计语言 · 表现力分级](DESIGN_LANGUAGE.md#表现力分级)）。

### 正例与反例

| 做 | 不做 |
| --- | --- |
| 空素材库：Soft 生成图形 + "把图片、视频、音频拖到这里" + "导入…" | 设置"连接器"列表为空时放插画（E0，用 32 图标） |
| 欢迎页：Vivid 生成图形占右半屏，左侧 Hero 标题与一个主按钮 | AI 助手空状态同时放 BrandBackdrop 和生成图形 |
| 没有封面的项目：CoverArt 生成图形 + 项目名首字 | 失败 Toast 里加插画 |
| 项目无法打开：Muted 生成图形 + 原因 + "重新定位…" | 用吉祥物或人物插画表达情绪 |
| 同一项目在各处（卡片、继续创作、最近打开）的生成图形一致（同一种子） | 素材网格里的排队占位比旁边的真实图片更鲜艳 |
