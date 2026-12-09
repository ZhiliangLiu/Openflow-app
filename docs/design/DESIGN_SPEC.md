# Openflow 桌面端设计规范

设计源为 [Openflow · Theme](https://www.figma.com/design/DoruiFxLIlXrBfCn0tEFkG/Openflow?node-id=12-665) 和 [Openflow · Components](https://www.figma.com/design/DoruiFxLIlXrBfCn0tEFkG/Openflow?node-id=13-4116)。屏幕示例以 Graphite 和 Precision 为基准，组件页额外展示 Tactile。实现保持 `StyleTheme × ColorPalette × Appearance` 三个独立维度，跟随系统模式及自定义配色继续由 `ThemeRegistry` 解析。尺寸为 GPUI 逻辑 px，Figma 尺寸比较以 16 px/rem 为基准。

本文拥有令牌取值与控件量测。原则、派生颜色、动效令牌见 [设计语言](DESIGN_LANGUAGE.md)；组件选择与交互状态见 [交互规范](UX_GUIDELINES.md)；共享组件接口见 [组件接口](COMPONENTS.md)；各界面目标见 [界面目标](SCREENS.md)；全部设计文档与按场景的查找入口见 [设计文档索引](README.md)。

[令牌与色板](figma/themeTokens.png) · [核心组件与状态](figma/themeCore.png) · [工作区组合预览](figma/themeWorkspace.png) · [工作包](WORK_PLAN.md)

## 颜色令牌与 Rust 映射

Figma 完整变量名为 `<配色及模式>/<下表路径>`，例如 `Graphite Dark/accent/default`。色值为 sRGB，八位表示 `#RRGGBBAA`。以下 30 个变量在六组配色中逐项与 `library/theme/src/palette.rs` 相符，**现有内置色值需要修改的项目为零**。

| Figma 路径 | `AppTheme` 字段 | Graphite Light | Graphite Dark | Paper Light | Paper Dark | Tide Light | Tide Dark | 用途 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `surface/canvas` | `colors.surface.canvas` | `#F3F3F3` | `#161616` | `#F3EEE4` | `#1B1815` | `#EEF2F7` | `#0E1320` | 窗口底色、主内容空白、画布底色 |
| `surface/panel` | `colors.surface.panel` | `#FFFFFF` | `#1E1E1E` | `#FBF8F2` | `#23201C` | `#F8FAFC` | `#141A29` | 侧栏、顶栏和状态栏、编辑区侧板、普通卡片 |
| `surface/sunken` | `colors.surface.sunken` | `#F7F7F7` | `#191919` | `#F5F0E6` | `#1E1B18` | `#F1F5F9` | `#111725` | 输入、下陷区域、次级内容 |
| `surface/raised` | `colors.surface.raised` | `#FFFFFF` | `#262626` | `#FFFDF8` | `#2C2823` | `#FFFFFF` | `#1B2234` | 浮层、菜单、弹窗、描边按钮基面 |
| `surface/node` | `colors.surface.node` | `#FFFFFF` | `#242424` | `#FFFDF8` | `#2A2622` | `#FFFFFF` | `#192032` | 画布节点卡 |
| `surface/scrim` | `colors.surface.scrim` | `#00000052` | `#00000080` | `#2B231A52` | `#0000008C` | `#0F172A52` | `#0000008C` | 模态遮罩 |
| `text/primary` | `colors.text.primary` | `#1A1A1A` | `#EDEDED` | `#2B2520` | `#EAE3D6` | `#0F172A` | `#E6EAF2` | 主文字 |
| `text/secondary` | `colors.text.secondary` | `#525252` | `#A8A8A8` | `#5E554B` | `#B5AB9C` | `#475569` | `#A3AEC2` | 次级文字 |
| `text/muted` | `colors.text.muted` | `#6B6B6B` | `#8F8F8F` | `#73685B` | `#998F80` | `#5F6E82` | `#8592AB` | 三级文字、占位符 |
| `text/on_accent` | `colors.text.on_accent` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#1B1815` | `#FFFFFF` | `#FFFFFF` | 主按钮文字 |
| `border/default` | `colors.border.default` | `#E0E0E0` | `#333333` | `#E3DACB` | `#3A342D` | `#DCE3EC` | `#273047` | 外框、输入描边 |
| `border/subtle` | `colors.border.subtle` | `#EBEBEB` | `#2A2A2A` | `#ECE5D8` | `#2F2A25` | `#E7ECF2` | `#1F2739` | 分隔线、表格行线 |
| `border/focus` | `colors.border.focus` | `#2563EB` | `#5B9BFF` | `#B4532A` | `#E39C73` | `#5B4FE0` | `#A6A0FF` | 焦点描边 |
| `accent/default` | `colors.accent.default` | `#2563EB` | `#2F6FEB` | `#B4532A` | `#D98B5F` | `#5B4FE0` | `#5F55EA` | 主操作、活动指示 |
| `accent/hover` | `colors.accent.hover` | `#1D4ED8` | `#2563D9` | `#9A4522` | `#E39C73` | `#4A3FCC` | `#5248DB` | 主操作悬停 |
| `accent/subtle` | `colors.accent.subtle` | `#2563EB1A` | `#3B82F629` | `#B4532A1A` | `#D98B5F24` | `#5B4FE01A` | `#7C74FF29` | 轻量强调、用户消息背景 |
| `accent/text` | `colors.accent.text` | `#1D4ED8` | `#7DB1FF` | `#9A4522` | `#E6A27C` | `#4A3FCC` | `#A6A0FF` | 链接、选中项文字 |
| `state/hover` | `colors.state.hover` | `#0000000A` | `#FFFFFF0D` | `#2B23140A` | `#FFF6E60D` | `#0F172A0A` | `#C8D2FF0D` | 悬停覆层 |
| `state/pressed` | `colors.state.pressed` | `#00000014` | `#FFFFFF1A` | `#2B231414` | `#FFF6E61A` | `#0F172A14` | `#C8D2FF1A` | 按下覆层 |
| `state/selected` | `colors.state.selected` | `#2563EB1F` | `#3B82F633` | `#B4532A1F` | `#D98B5F33` | `#5B4FE01F` | `#7C74FF33` | 选中项背景 |
| `status/success` | `colors.status.success` | `#15803D` | `#4ADE80` | `#367033` | `#8BC48A` | `#0F7B55` | `#34D399` | 成功 |
| `status/warning` | `colors.status.warning` | `#B45309` | `#FBBF24` | `#975A06` | `#E0B35A` | `#A84E07` | `#FBBF24` | 警告 |
| `status/danger` | `colors.status.danger` | `#C81E1E` | `#F87171` | `#B42318` | `#EF8A7A` | `#D02A1E` | `#F87171` | 危险 |
| `status/info` | `colors.status.info` | `#2563EB` | `#60A5FA` | `#2F6B9A` | `#8DB8DB` | `#0B66C2` | `#60A5FA` | 信息 |
| `canvas/grid` | `colors.canvas.grid` | `#DADADA` | `#262626` | `#E2D9C9` | `#2A2622` | `#D5DDE8` | `#1A2133` | 画布网格 |
| `canvas/edge` | `colors.canvas.edge` | `#8A8A8A` | `#6E6E6E` | `#8F8170` | `#75695C` | `#7D8DA3` | `#56627E` | 普通连线 |
| `canvas/edge_active` | `colors.canvas.edge_active` | `#2563EB` | `#5B9BFF` | `#B4532A` | `#E39C73` | `#5B4FE0` | `#A6A0FF` | 活动连线 |
| `canvas/port` | `colors.canvas.port` | `#737373` | `#8F8F8F` | `#73685B` | `#998F80` | `#5F6E82` | `#8592AB` | 端口 |
| `effect/shadow` | `colors.effect.shadow` | `#0000001F` | `#00000099` | `#3A2A1424` | `#00000099` | `#0F172A1F` | `#00000099` | 投影 |
| `effect/highlight` | `colors.effect.highlight` | `#FFFFFFB3` | `#FFFFFF14` | `#FFFFFFCC` | `#FFF6E61A` | `#FFFFFFB3` | `#C8D2FF14` | 顶部内高光 |

- **表面落位**：应用窗口、页面和画布为 `surface.canvas`。普通侧栏、AI 侧栏、顶栏、状态栏、卡片同用 `surface.panel`。弹窗、浮动工具条和菜单为 `surface.raised`。输入为 `surface.sunken`，画布节点为 `surface.node`。Light 的 panel、raised 与 node 可同色，层次由边框、间距、遮罩和投影表达。
- **合成状态**：Figma 中主按钮按下态叠放 `accent.hover` 和 `state.pressed`，按上表顺序得到 `#1B48C7`、`#3B73DD`、`#914221`、`#E6A57F`、`#453CBF`、`#5E56DF`。默认描边按钮的悬停／按下也在 `surface.raised` 上叠加对应状态色。把上层 RGBA 合成到基色。
- **禁用**：按钮使用 Kit 的禁用样式（实心变体底色降到 15%，文字 `muted_foreground` 50%，`gpui-component-0.12.0/src/button/button.rs:1396-1420`），不再叠加整体透明度；输入为 `state.hover` 底、`text.muted` 文字、无描边；其余自绘控件整体透明度 45%（`disabled_opacity()`）。没有独立的 `text/disabled` 颜色变量。禁用排在选中、按下、悬停之前。
- **焦点**：`border.focus` 使用下表 2 px 描边，保持原有尺寸并保留键盘焦点可见性。图稿中主按钮焦点描边与填充同色时，以贴邻表面对比的可见环表示，使用对比检查所需的外环位置。
- **语义色**：危险实底按钮的字为 `surface.canvas`，主按钮的字为 `text.on_accent`。状态文本、边框和图标按 `status.*` 着色，状态含义同时通过图标或文字表达。
- **补充读值 API**：按下主色映射为 **NEW: `AppTheme::accent_pressed()`**，45% 禁用透明度为 **NEW: `StyleTokens::disabled_opacity()`**，2 px 焦点宽度为 **NEW: `StyleTokens::focus_ring_width()`**。这些来自组件画法，继续允许按现有 30 项格式导入自定义配色。

## 几何、间距和光影映射

Figma 完整变量名为 `Precision/<路径>` 或 `Tactile/<路径>`。两种外观模式共用几何值。下表逐项对应 `style.rs`，两组现有值均已符合图稿。Precision 默认 `Size::Small`，Tactile 默认 `Size::Medium`。从小到大的间距用量见下表和对应组件，图稿没有另设通用间距集合。

| Figma 路径 | `AppTheme` 字段 | Precision | Tactile |
| --- | --- | ---: | ---: |
| `radius/xs` | `style.radius.xs` | 2 | 6 |
| `radius/sm` | `style.radius.sm` | 4 | 8 |
| `radius/md` | `style.radius.md` | 6 | 10 |
| `radius/lg` | `style.radius.lg` | 6 | 14 |
| `radius/full` | `style.radius.full` | 999 | 999 |
| `border/width` | `style.border.width` | 1 | 1 |
| `border/divider_width` | `style.border.divider_width` | 1 | 0 |
| `border/control_width` | `style.border.control_width` | 1 | 0 |
| `space/panel_gap` | `style.space.panel_gap` | 0 | 8 |
| `space/panel_inset` | `style.space.panel_inset` | 0 | 8 |
| `space/panel_padding` | `style.space.panel_padding` | 12 | 16 |
| `space/section_gap` | `style.space.section_gap` | 12 | 16 |
| `space/control_height` | `style.space.control_height` | 24 | 32 |
| `space/control_padding_x` | `style.space.control_padding_x` | 8 | 10 |
| `space/control_gap` | `style.space.control_gap` | 4 | 8 |
| `space/node_padding` | `style.space.node_padding` | 10 | 14 |
| `space/row_height` | `style.space.row_height` | 24 | 32 |
| `font/size_sm` | `style.font.size_sm` | 12 | 12 |
| `font/size_md` | `style.font.size_md` | 14 | 14 |
| `font/size_lg` | `style.font.size_lg` | 16 | 16 |
| `elevation/panel_blur` | `style.elevation.panel_blur` | 0 | 24 |
| `elevation/panel_y` | `style.elevation.panel_y` | 0 | 8 |
| `elevation/panel_spread` | `style.elevation.panel_spread` | 0 | -4 |
| `elevation/popover_blur` | `style.elevation.popover_blur` | 16 | 40 |
| `elevation/popover_y` | `style.elevation.popover_y` | 4 | 16 |
| `elevation/popover_spread` | `style.elevation.popover_spread` | -4 | -8 |
| `elevation/node_blur` | `style.elevation.node_blur` | 0 | 12 |
| `elevation/node_y` | `style.elevation.node_y` | 0 | 4 |
| `elevation/control_blur` | `style.elevation.control_blur` | 0 | 2 |
| `elevation/control_y` | `style.elevation.control_y` | 0 | 1 |
| `highlight/offset_y` | `style.highlight.offset_y` | 0 | 1 |
| `material/backdrop_blur` | `style.material.backdrop_blur` | 0 | 24 |
| `canvas/grid_size` | `style.canvas.grid_size` | 16 | 24 |
| `radius/panel` | `style.radius.panel` | 0 | 14 |
| `border/panel_outline` | `style.border.panel_outline` | 0 | 1 |

投影按 `AppTheme::shadow(Elevation::{Control, Node, Panel, Popover})` 读取，横向偏移均为 0，node/control 的 spread 为 0，颜色取 `effect.shadow`。顶部内高光颜色取 `effect.highlight`，Tactile 的纵向偏移为 1 px，模糊与扩散均为 0。Precision 省略 0 强度效果。Tactile 浮层的背景模糊为 24 px（Precision 0）；若当前窗口渲染路径缺少背板模糊能力，落实实底、边框、阴影，并把模糊差异记入验收结果。画布样例 Precision 的普通线宽 1.5、活动线宽 2、圆点直径 2，已有 `style.canvas.edge_width`、`edge_active_width`、`grid_dot`。Tactile 对应已有 2 / 2.5 / 2。

### 尺寸集合

Figma `Size` 集合中的 `<档>/<字段>` 如下。共享自绘控件通过 **NEW: `StyleTokens::size_metrics(size)`** 读取与 Figma 同名的字段（`SizeMetrics`），可直接匹配 Kit 的地方继续用 Kit 尺寸档。显式自定义 `Size::Size(_)` 的 Kit 调用保留原来的尺寸处理。

| Figma 路径 | Rust 映射 | xs | sm | md | lg |
| --- | --- | ---: | ---: | ---: | ---: |
| `*/button_height` | Kit `Button::with_size`，默认档对应 `style.space.control_height` | 20 | 24 | 32 | 32 |
| `*/input_height` | Kit `Input/Select::with_size`，默认档对应 `style.space.control_height` | 20 | 24 | 32 | 44 |
| `*/text` | Kit `Size` 文字尺寸，共享读取用 `style.size_metrics(size).text` | 12 | 14 | 14 | 16 |
| `*/button_text` | 同 `Size/*/text`，沿用 Kit 按钮文字档 | 12 | 14 | 14 | 16 |
| `*/button_padding_x` | Kit `Button::with_size`，默认档 `style.space.control_padding_x` | 4 | 8 | 10 | 12 |
| `*/input_padding_x` | Kit `Input::with_size`，默认档 `style.space.control_padding_x` | 4 | 8 | 10 | 12 |
| `*/gap` | 默认档 `style.space.control_gap`，其余按 Kit 尺寸表 | 4 | 4 | 8 | 8 |
| `*/icon` | Kit `Icon::with_size`，对有差异的控件以图稿为准 | 12 | 14 | 16 | 18 |
| `*/switch_width` | Kit `Switch::with_size`，共享读取见下文 | 28 | 28 | 36 | 44 |
| `*/switch_height` | Kit `Switch::with_size`，共享读取见下文 | 16 | 16 | 20 | 24 |
| `*/checkbox` | Kit `Checkbox/Radio::with_size`，共享读取见下文 | 12 | 14 | 16 | 18 |
| `*/tag_text` | Kit `Tag::with_size`，共享读取见下文 | 10 | 10 | 12 | 14 |
| `*/tag_padding_x` | Kit `Tag::with_size`，共享读取见下文 | 6 | 6 | 8 | 10 |
| `*/list_row_height` | 默认档 `style.space.row_height` 只等同 Precision sm，菜单/树按本行 | 20 | 24 | 28 | 40 |
| `*/table_row_height` | Kit `Table::with_size`，共享读取见下文 | 26 | 30 | 32 | 40 |
| `*/tab_height` | Kit `Tab::with_size`，共享读取见下文 | 20 | 24 | 32 | 36 |
| `*/tab_underline_height` | Kit `Tab::with_size`，共享读取见下文 | 26 | 30 | 36 | 44 |

### 字体

Figma 没有本地文字样式，以下角色由可见文字层量得。AUTO 列为样例中观察到的行盒高度，并作为 GPUI 对齐目标。控制台、数字、路径及快捷键保留等宽。字体取可用的 PingFang SC / JetBrains Mono，其他平台使用系统 CJK / monospace 回退，沿用同尺寸和行高。平台回退是实现规则。

| Figma 图层用途 | 字体 | 字号 / 行高 | 字重 | Rust 映射 |
| --- | --- | --- | --- | --- |
| 页标题（A2、D4、D5 等） | PingFang SC | 26 / 36 AUTO | 600 | NEW: `TypographyRole::PageTitle` |
| 编排用组件族标题 | PingFang SC | 22 / 31 AUTO | 600 | 参考图标注 |
| 屏幕弹窗标题（A4、D9） | PingFang SC | 16 / 20 AUTO | 600 | Kit `DialogTitle`：gpui-kit 只从纯文本 `.title()` 派生弹窗无障碍名称，因此标题必须以纯文本传入，字号与行高随 Kit |
| 通用弹窗 / 设置组标题 | PingFang SC | 16 / 22 AUTO | 600 | `style.font.size_lg`；NEW: `TypographyRole::SectionTitle` |
| 工作区标题栏 / AI 标题 | PingFang SC | 14 / 20 AUTO | 600 | `style.font.size_md`；NEW: `TypographyRole::PanelTitle` |
| 控件 xs/sm/md/lg | PingFang SC | 12/17、14/20、14/20、16/22 AUTO | 400，按钮 / 活动标签 500 | `Size/*/{text,button_text}`；NEW: `TypographyRole::Control`、`Button` |
| 多行正文输入 | PingFang SC | 14 / 21（150%） | 400 | `style.font.size_md`；NEW: `TypographyRole::Multiline` |
| 侧栏导航 | PingFang SC | 13 / 18 AUTO | 400–500 | NEW: `TypographyRole::Navigation` |
| 辅助文字／小标签 | PingFang SC | 12 / 17 AUTO | 400／500 | `style.font.size_sm`；NEW: `TypographyRole::Caption`、`FieldLabel` |
| 分组眉标 | PingFang SC | 11 / 15 AUTO | 400–500 | NEW: `TypographyRole::Eyebrow` |
| Tag xs/sm/md/lg | PingFang SC | 10/14、10/14、12/17、14/20 AUTO | 500 | `Size/*/tag_text`；NEW: `TypographyRole::Tag` |
| Kbd / 快捷键 / 状态 / 代码 | JetBrains Mono | 10/13、11/15、12/16、14/18 AUTO | 400 | NEW: `TypographyRole::Shortcut`、`Metadata`、`Code` |

`TypographyRole` 由 **NEW: `StyleTokens::typography(role, size)`** 提供字族、字号、行高和字重。画板的英文说明、装饰标题及 Lucide 矢量按其参考图识别，应用文字用以上角色。GPUI 用户界面缩放沿用现有偏好设置。

### Kit 投影中的改动清单

| 现有投影 | 目标 |
| --- | --- |
| `kit.popover: panel` | `surface.raised` |
| `kit.status_bar: sunken` | `surface.panel`，屏幕示例的边界用 `border.subtle` |
| `kit.primary_active`、`kit.button_primary_active: accent.hover` | `AppTheme::accent_pressed()` |
| `kit.button_hover`、`kit.button_active: state.hover/pressed` | 默认描边按钮保留 `raised` 基底，合成对应覆层 |
| `kit.secondary`、`kit.button_secondary: raised` | Secondary 变体为 `state.hover`，描边型使用默认按钮样式 |
| `kit.secondary_hover`、`kit.button_secondary_hover` | 当前为 `state.hover`，按实现规则提高到 `state.pressed`；按下再叠 `state.hover` |
| `kit.danger_foreground`、`kit.button_danger_foreground: on_accent` | 实底危险按钮用 `surface.canvas` |
| `kit.danger_hover/active`、`kit.button_danger_hover/active: status.danger` | 基色叠加 `state.hover` / `state.pressed` |
| `kit.link_hover: accent.hover`、`kit.link_active: accent.default` | 文本保留 `accent.text`，交互使用下划线／覆层 |
| `kit.switch: sunken`、`kit.switch_thumb: panel` | 关轨道 `state.pressed`、拇指 `surface.raised`；开轨道 `accent.default`、拇指 `text.on_accent`。Kit 单一 thumb 字段作为关态，组件层承载开态。 |
| `kit.table_head: raised` | `surface.sunken` |
| `kit.tab_bar_segmented: raised` | 外壳用 `state.hover`，分段选中项用 `surface.raised` |
| `kit.sidebar_border`、`kit.title_bar_border`、`kit.status_bar_border: border.default` | 分隔线 `border.subtle`，Precision/Tactile 的实体面板边框分别由对应几何令牌决定 |
| `kit.sidebar_accent_foreground: text.primary` | 导航选中文字 `accent.text` |
| `kit.font_family`、`kit.mono_font_family` | 显式从字体角色解析到当前平台可用字体，跟随现有缩放设置 |
| 输入、菜单、弹窗的组件层 | `kit.input` 仍提供描边。共享控件分别取 `surface.sunken` 和 `surface.raised`，使用具体组件尺寸和状态。 |

`kit.rs` 负责 Kit 全局投影，组件外壳读取 `AppTheme` 时保持语义一致。Kit 的通用布尔 `shadow` / `focus_ring` 无法表达每档阴影和线宽，复用组件的样式扩展点承载差异。状态覆层、间距和字体的实现以语义角色为单位。

## 控件规范

状态优先级为禁用、按下、悬停、默认，选中是持久状态，键盘焦点独立可见。图稿未绘出的悬停／按下态按通用覆层处理，选中态只用于有持久选择语义的控件。光标遵循 [设计语言 · 光标](DESIGN_LANGUAGE.md#光标)：按钮、菜单项、标签页、可选列表行和卡片用箭头，只有链接与类链接文字用手形；可编辑文字用 I-beam，画布移动和拖拽区域保留相应操作光标。图标按钮保留可访问名称及工具提示。

### 按钮

| 变体 | 默认 | 悬停 | 按下 | 选中／打开 |
| --- | --- | --- | --- | --- |
| Primary | `accent.default` / `text.on_accent`，无边框 | `accent.hover` | `accent.hover` + `state.pressed` | 单次命令无选中态 |
| Default / Outline | `surface.raised` / `text.primary`，描边 `border.default` | 基面 + `state.hover` | 基面 + `state.pressed` | 同类切换优先使用 Segmented |
| Secondary | `state.hover` / `text.primary`，无边框 | `state.pressed` | `state.pressed` + `state.hover` | `state.selected` / `accent.text` |
| Ghost | 透明 / `text.primary` | `state.hover` | `state.pressed` | `state.selected` / `accent.text` |
| Icon | 沿用所选变体，边长取按钮高度 | 同变体 | 同变体 | 工具切换跟随 Ghost 或 Segmented |
| Danger | `status.danger` / `surface.canvas` | 基色 + `state.hover` | 基色 + `state.pressed` | 单次命令无选中态 |
| Link | 透明 / `accent.text` | 保持可辨读的强调色，显示下划线 | `accent.text` + `state.pressed` 作用于命中区域 | 导航选中交给所属导航组件 |

字号、高度、横向内距、图标和间距读取 Size 表。Precision xs 圆角 4，其余为 6。Tactile xs 为 8，其余为 10。焦点环用 2 px `border.focus`，禁用规则见上文颜色说明。Primary、Default、Danger 在图稿中使用 Control elevation，按下去除该层。图标和文字使用同一前景色，分段按钮之间共用边界，外缘保持圆角。Secondary、Danger、Link 的扩展交互来自通用状态规则。页面实例中有用 `Default/Outline` 外观表现的次操作，按所在屏幕匹配。 [尺寸与变体](figma/familyButtons.png) · [按钮状态](figma/familyButtonStates.png) · [组件集](figma/variantsButton.png) · [补充样式](figma/variantsButtonStyles.png)

### 输入、选择与文件夹

- **Input**：高度 20/24/32/44，横向内距 4/8/10/12，圆角同按钮，默认 `surface.sunken`、`border.default` 和 1 px Precision 描边。Tactile 普通控件按 `control_width` 使用 0 px；需要表达错误、焦点或实例明确描边时保留对应描边。占位 `text.muted`，值 `text.primary`。悬停描边换为 `border.strong()`，焦点 2 px `border.focus`，错误 1 px `status.danger` 加下方错误文字，禁用见上文。只读字段允许与禁用状态有明确区别。
- **Textarea**：组件示例 320×88，纵向 padding 8，横向 Precision 8 / Tactile 10，圆角 6 / 10，正文 14/21，可换行。容器宽度由表单提供。A4 使用 68 高、10 内距、4 圆角和 12/17 正文，细节以对应屏幕为准。
- **Select / Combobox**：与 Input 同尺寸，尾部为 chevron，打开后方向翻转并保留焦点描边。下拉层对齐触发器的可用宽度，`surface.raised`、1 px `border.default`、Popover elevation、圆角 6/10，内距 4、行间距 2。列表按档取行高，横内距 8，分组标题 11/15 muted，选中用 `state.selected` 和勾选标记。NumberInput 尾部增减按钮、InputTag 内部标签及移除按钮使用对应共享组件，允许内容收缩和换行。
- **Folder picker**：上置标签、下置说明，文件夹路径和 Choose 为同高的一行。路径槽弹性填充且最小宽为 0，可视觉省略长路径，完整值仍可读取。Choose 按钮保持自身宽度并放到下一行当窄宽不足，提交期间操作禁用。调用现有系统文件夹选择器。

[输入控件](figma/familyInput.png) · [输入状态与多行输入](figma/familyInputStates.png) · [Input 组件集](figma/variantsInput.png) · [Select 组件集](figma/variantsSelect.png)

### Dialog / AlertDialog

- **通用 Dialog**：组件示例外宽 392，实际宽度取 `layout.dialog_sm/md/lg` 三档；1 px `border.default`、圆角 `radius.overlay`（10/16）、`surface.raised` 和 `Elevation::Overlay`；顶边位于视口高 15%（最小 48）。使用 `surface.scrim` 遮罩。Header 内距 12/16，左 16/22 半粗标题，右关闭按钮。正文 16，字段间隔 12，标签与输入相距 4。底部示例为 `surface.sunken`、上下 12／左右 16，操作右对齐且相距 8，取消在前、主操作在后。
- **AlertDialog**：组件示例外宽 440，统一 padding 20、区块间距 12，标题 16/22、说明正文可换行。破坏性确认保留明确目标与危险按钮。屏幕实例 C3 宽 456，D9 宽 460，均为 20 内距、14 区块间距。
- **新建项目 A4**：外宽 440，边框 1，内距 20，区域间距 14，16/20 标题。内宽 398 = 440 − 2×(20+1)。Folder 行 398，示例为 288 路径 + 8 间隔 + 102 Choose。标签和说明为 12/17，区内间距 6。初始指令输入宽 398、高 68；底部 1 px `border.subtle`，取消和创建右对齐，间距 8。A8 已有内容提示保持同套层级及可选操作。
- **实现规则**：优先宽度来自对应画板，实际外宽限制为 `min(优先宽度, 可用视口宽度 − 48px)`，视口极窄时按可用区缩减安全边距。内容和字段用 `w_full().min_w_0()` 放在已扣除 padding 的内层。输入行用可收缩的路径槽搭配保留自然宽度的按钮。长提示和标签正常换行，操作区不足时整组换行或堆叠。弹窗过高时滚动正文，标题及操作保留在视口内。焦点陷阱、关闭后焦点恢复、取消、报错和提交状态沿用 Kit。

[组件样例](figma/familyDialogs.png) · [新建项目 Light](figma/screenA4NewProjectLight.png) · [新建项目 Dark](figma/screenA4NewProjectDark.png) · [已有文件夹](figma/screenA8ExistingFolderDark.png) · [文档冲突](figma/screenC3SaveConflictDark.png)

### 菜单与浮层

- **DropdownMenu / ContextMenu**：示例宽 220，内容随长标签扩展并限制到窗口。外层 4 内距、1 px `border.default`、`surface.raised`、Popover elevation、`radius.md` 6/10。行高 20/24/28/40，左右 padding 8，行圆角 4/8。左侧按需预留图标／勾选列，正文靠左、文字 12/14/14/16。尾部排列快捷键和子菜单箭头，快捷键 JetBrains Mono，xs/sm 10/13、md 12/16、lg 14/18，颜色为 `text.muted`。分组以 1 px `border.subtle` 分隔，样例分隔占 2 px（含边线）；危险条目字色用 `status.danger`。普通悬停用 `state.hover`，按下用 `state.pressed`，键盘高亮及当前选择可用 `state.selected`，勾选态有标记。禁用淡化，用箭头。
- **定位、可操作性**：鼠标触发从事件位置锚定，在窗口四边内翻转或夹紧；工具条、下拉和子菜单从触发器锚定。保留箭头导航、Esc、外点关闭、已注册快捷键及焦点回归。Canvas 空白处菜单首列为 Add node / Undo / Redo，图标和提示取现有操作，选中节点／边的菜单沿用同一规范。 B2 是 Add node 打开后的搜索面板，右键菜单外观来自本组件族。
- **Tooltip**：4×8 内距，圆角 4/8，背景 `text.primary`、前景 `surface.canvas`，文字 12/17。**Popover** 示例宽 300，内距 12/16、区间距 10、圆角 6/14。**Popconfirm** 示例宽 260、12 内距、10 区块间距，底部按钮沿用确认语义。浮层锚定及颜色同菜单，长正文换行。Tooltip、标题和分隔线使用普通光标。

[菜单样例](figma/familyMenus.png) · [Menu 组件集](figma/variantsMenu.png) · [Tooltip / Popover / Popconfirm](figma/familyPopovers.png)

### 切换、导航与工具栏

- **Checkbox / Radio**：图标方／圆尺寸 12/14/16/18，尺寸间距 4/4/8/8；复选框圆角为 2/6。Off 用 `surface.sunken`、`border.default`。On / Mixed 用强调色，白勾或短横按 `text.on_accent`，Radio 以中心点区分。Switch 分别为 28×16、28×16、36×20、44×24，轨道 pill，内距 2，Off 为 `state.pressed` 加 `surface.raised` 拇指，On 为 `accent.default` 加 on-accent thumb。可操作标签与控件同属命中区。
- **Segmented**：外壳圆角 `radius.md`，底色 `surface.sunken` 加 1 px `border.hairline()`，垫边及项间距各 2，项高 20/24/32/36、项圆角 `radius.sm`。选中项为 `surface.raised` + `Elevation::Control`、正文主色 500，非选中用次级色；悬停／按下覆层共用，选中在失焦后仍可见。
- **Tabs**：Underline 高 26/30/36/44，底部有 1 px 线，选中以 2 px `accent.default` 下划线和中等字重 `text.primary` 表达，其余为 `text.secondary`。示例 sm 选项左右 8，项间 4。工作区文档 Tab 使用 B1 的实底选中变体：26 高、左右 10、图标间距 6、圆角 5，选中 `surface.raised`，关闭按钮具有独立命中区。
- **Sidebar / Tree**：全局导航宽 232、内距上/下 12、左右 10，导航项 30 高、左右 10、间距 4、圆角 6。文件侧栏宽 232、内距 10×8，Files/Outline/Assets/Skills 采用 Underline；树容器内距 4、1 px 描边，行高 sm 24、左右起始 8、圆角 4，每层缩进 14。普通 `text.primary`，选中 `state.selected` + `accent.text`，展开状态显示 chevron，焦点保留。Outline 示例行高 26、圆角 5、状态点 6 px。
- **工作区工具层**：B1 顶栏 44 高、横距 14、项距 12；文档标签条 34 高、横距 8；底栏 24 高、横距 10、项距 16。三者 `surface.panel`，1 px `border.subtle` 分层。CanvasToolbar / RunBar 34 高、1 px 边、圆角 8、`surface.raised`，前者内距 4、项距 2，后者左侧加到 10、项距 8。ZoomBar 166×34、4 内距、圆角 6，Minimap 168×104、圆角 6。工具切换态用选中标记，主运行操作使用强调色。Tactile 工作区组合遵循 style 的 panel inset/gap/elevation。
- **AI 侧栏**：B1 宽 400，面板底色，Header 44 高／横内距 12，消息区域内距与项距 12，Composer 使用 sunken 及 1 px 描边。底部模型选择和上下文读数与正文分区，正文卡片按消息规范。窄窗可保留当前折叠和拖拽分栏行为。

[选择控件](figma/familyChoices.png) · [Checkbox](figma/variantsCheckbox.png) · [Radio](figma/variantsRadio.png) · [Switch](figma/variantsSwitch.png) · [Segmented](figma/variantsSegmented.png) · [Tabs 样例](figma/familyTabs.png) · [Tabs 组件集](figma/variantsTabs.png) · [侧栏和窗口栏](figma/familyShell.png) · [工作区 Light](figma/screenB1WorkspaceLight.png) · [工作区 Dark](figma/screenB1WorkspaceDark.png)

### 卡片、表格与设置

- **Card / GroupBox**：通用卡片底 `surface.panel`，1 px 边框。GroupBox 例宽 420，内距及区间距 12/16、圆角 6/14，标题 16/22。交互卡悬停、按下和选中按 [交互规范 · 交互状态](UX_GUIDELINES.md#交互状态)。Project/Card 原件 262×186、圆角 8，封面区高 118，元信息横距 12，标题 13/18 medium、元信息 11/15、进度线 3 px。网格列宽随可用空间适配。Asset/GridItem 为 190×174、8 内距、项距 6、圆角 6，缩略区 172×110、圆角 4，12/17 元信息。
- **表格**：按档行高 26/30/32/40，表头次级字、`surface.sunken`，普通行随面板、分隔线用 `border.subtle`。可选／可打开行展示 `state.hover`、`state.pressed`、`state.selected` 及键盘焦点。Project/TableRow 44 高，MCP 表 30 高（状态点 6），日志行 40，模型概览／详情用各自组件，文字与媒体模型新列表行 48。文字列可缩短显示，动作列保留余量，数字与技术标识可用等宽。
- **设置外壳**：D 系列基准 1440×900。左导航 232，1 px 分隔，内容上 48／左右 48／下 40，节间距 20。页标题 26/36，页面动作和标题同排且靠右；不足宽时动作换行。页面主体纵向滚动，列表/详情布局按各屏样例。
- **偏好组**：设置页内容列宽上限 720（`SETTINGS_COLUMN_MAX_WIDTH`，窄窗时为可用宽），在页标题下左对齐；同页所有卡片、组框、表格面和列表／详情区都占满该列（详情排在表格下方），共用左右边缘，页标题右侧操作与列右缘对齐。卡内距／组距 12/16，组行内距 10×12、左右间距 12，左边主标签和说明相隔 2，右边放即时设置（示例 Select 150、数值 80、Switch 自然宽）。较窄时说明换行，控件可移到文字下方。
- **编辑表单**：弹窗、长路径、凭证采用上置标签（控件上方 4–6），字段之间 12，说明与错误在控件下方。紧凑高级选项可用 Form 示例的 84 px 左标签列、12 px 列间距和可缩的约 298 px 控件列。连接器 D5 描绘 MCP 表及 A2A 组，D9 描绘新增表单。已有浏览器路径、Web Search、Web Fetch 设置沿用上置标签的组卡，与同页其他卡片同宽；路径、密钥、提供商选择等单个字段占满卡宽，最大结果数、超时等短数值字段等分并排，整组保存放在字段堆栈之后靠右，错误留在对应字段下方。此三组复用 GroupBox，属于现有功能的实现落位规则。

[Form / GroupBox / Accordion](figma/familyForms.png) · [表格](figma/familyTable.png) · [Table 组件集](figma/variantsTable.png) · [设置组件](figma/familySettings.png) · [连接器](figma/screenD5ConnectorsDark.png) · [添加 MCP](figma/screenD9AddMcpServerLight.png) · [外观](figma/screenD4AppearanceLight.png)

### 反馈与其他组件

| 组件 | 规范及图稿 |
| --- | --- |
| Alert / Notification | Alert 示例宽 380，内距 10×12、图标距 10、圆角 6/10。基色 panel + hover，边框和图标按语义色。Notification 示例宽 340、内距 12×14、圆角 6/14、raised + border.default + Popover elevation，右上堆叠，14/20 文本、语义图标和可操作的关闭按钮。 [反馈](figma/familyFeedback.png) · [Alert](figma/variantsAlert.png) |
| Tag / Badge / Kbd | Tag 纵距 2、横距按 Size、圆角 2/6。中性底 pressed + secondary 字，强调底 panel + accent.subtle / accent.text，语义变体沿用轻强调底，边框与文字取对应状态色。Badge 数字示例最小 14×14、圆角 999、横距 4，danger 底、`surface.canvas` 字。Kbd 独立键帽 raised、圆角 2、内距 1×5、键间 2，xs/sm 字 10/13 Mono。被动状态项保持箭头。 [标签族](figma/familyTags.png) · [Tag](figma/variantsTag.png) · [Kbd](figma/variantsKbd.png) |
| Tree 辅件 / Empty / Pagination | Empty 样例宽 320、内距 24、项距 8、圆角 6/14，40×40 hover 色图标容器，标题 14/20 medium，说明 12/17 secondary。页面级空状态的高度由父级决定，构图见 [交互规范 · 空、加载、错误与成功](UX_GUIDELINES.md#空加载错误与成功)。分页按钮项距 4，边长取按钮尺寸，当前项用 Secondary，禁用遵循通用规则。滚动条轨道低对比，拖动柄按 border.default / text.muted 悬停，保持现有滚动。 [树、分页、空状态及滚动条](figma/familyTree.png) · [项目空状态](figma/screenA6EmptyProjectsLight.png) |
| Slider / Progress / Spinner / Skeleton | Slider 4 高轨道、圆角 2、pressed 轨道、主色进度，14 px 拇指用 raised 基面加 2 px 强调边。Progress 条高 6、圆角 3，正常主色／错误 danger，标签间距 6。Spinner 样例直径 16/24，ProgressCircle 40。Skeleton 10 高、圆角 2、间距 8，底用 state.pressed。 [进度与加载](figma/familyProgress.png) |
| Accordion / Separator | Accordion 收合标题有 chevron，边框 1、圆角 6/10，分组内展开内容沿用 Form 内距。Divider 用 border.subtle 或 GroupBox 内的 border.default，厚度由 divider_width 或屏幕显式定义，禁用命中。 [表单族](figma/familyForms.png) |
| ColorPicker / ImageViewer | 调色框示例 200 宽、10 内距／项距、raised 和描边，有色块和 Hex 输入。图片查看器用 scrim，示例工具条高 32、4 内距、2 间隔、圆角 6、raised，缩放和关闭有独立命中区。 [颜色与图片](figma/familyMediaTools.png) |
| Message / Attachment / Mention / Command | 用户气泡用 accent.subtle；助手正文用 panel。消息区域允许换行，附件有图标、名称及可移除操作。Mention 框示例宽 260、内距 4、项距 2、raised、可选行以 selected 标识。全局命令搜索参考 A7。 [消息和命令](figma/familyMessages.png) · [A7](figma/screenA7GlobalCommandDark.png) |
| Agent / Canvas | 工具调用、审批和待办卡示例宽 376、内距 10、圆角 8、sunken + border，紧凑行间距 6/8/4。Canvas/Node 示例宽 210、圆角 6、node 面，普通 1 px border.default、选中 2 px border.focus，标题 38 高、正文内距 10；端口外径 9、描边 1.5。Add node 面板 B2 宽 420、内结果区内距 6、行距 2、sm 行高，底部 sunken 指南条。 [自绘组件](figma/familyCanvas.png) · [B2](figma/screenB2AddNodeLight.png) |
| VideoPlayer / Media | 样例 420×273，sunken 外壳、1 px 描边、圆角 6/14，上方画面 canvas、下方 panel 控件条；控件区 padding 8×10、间距 6，进度轨 4 高，图标按钮、时间及速度标记留在一组，窄窗按现有能力自适应。 [媒体](figma/familyVideo.png) |
| 图标 | Lucide 源组件为 24×24，显示尺寸按控件档与对应图稿，stroke 使用当前语义前景。已有应用图标库提供同名图标时复用。 [Lucide 图标页](figma/lucideIcons.png) |

### 首页、项目及素材布局

- **A1 首页**：主区上 56／左右 48／下 40，区间距 28。Composer 为 panel、1 px 边框、圆角 10、内距 16、项距 12。活动区宽 300、内距 16、项距 14，以 panel 和竖分隔线区分。进度列表和最近项目使用现有状态数据。
- **A2/A3 项目**：主区上 48／左右 48／下 40、组距 20。在标题行右侧放打开和新建，筛选行项距 8，网格／列表切换靠右，网格间距 12；空结果用 A6。A5 欢迎页沿用 232 宽的侧栏与分隔线，主区内将标题和入口居中。
- **C4 素材库**：沿用项目页标题及外边距，库区域列间距 16。缩略卡和详情使用对应面板色，选择、导入和预览沿用现有操作。C5–C6 使用媒体预览，C7/C9 为添加到画布与其反馈。

## 参考图索引

PNG 由 Figma 节点直接导出。它们按缩小比例提供视觉参照，尺寸以 Figma 节点和本文量测值为准。Components 页的 `04 · Component Library (backup)` 为历史备份，使用同页的主版本作为实现依据。

### Screen Components

| 组件 | Figma 节点 | PNG |
| --- | --- | --- |
| Project/Card | `39:15172` | [打开](figma/projectCard.png) |
| Project/TableRow | `39:15432` | [打开](figma/projectTableRow.png) |
| Asset/GridItem | `39:17278` | [打开](figma/assetGridItem.png) |
| Settings/ProviderRow | `39:17903` | [打开](figma/settingsProviderRow.png) |
| Settings/ModelRow | `39:17955` | [打开](figma/settingsModelRow.png) |
| Settings/LogRow | `39:19225` | [打开](figma/settingsLogRow.png) |
| Agent/ToolCall | `39:24577` | [打开](figma/agentToolCall.png) |
| Agent/PatchApproval | `39:24587` | [打开](figma/agentPatchApproval.png) |
| Agent/Todo | `39:24602` | [打开](figma/agentTodo.png) |
| Settings/MCP servers table | `39:28442` | [打开](figma/settingsMcpServers.png) |
| Settings/Text model row | `45:37544` | [打开](figma/settingsTextModelRow.png) |
| Settings/Media model row | `45:37729` | [打开](figma/settingsMediaModelRow.png) |

### Theme / 05 · Screens

A 为首页和项目，B 为工作区，C 为文档和素材，D 为设置。插件市场、白模预演及部分现有设置子页没有独立屏幕稿，沿用对应外壳和组件。B2 描绘添加节点搜索，画布右键菜单采用 [Menu 组件集](figma/variantsMenu.png)。文件夹字段取 A4，独立通用 Tooltip、Tag 和 Empty 等图稿见上文。

| 屏幕 | Graphite Light | Graphite Dark |
| --- | --- | --- |
| A1 · 首页 | [Light](figma/screenA1HomeLight.png) (`39:20028`) | [Dark](figma/screenA1HomeDark.png) (`34:14089`) |
| A2 · 项目 · 网格 | [Light](figma/screenA2ProjectGridLight.png) (`39:20882`) | [Dark](figma/screenA2ProjectGridDark.png) (`39:14983`) |
| A3 · 项目 · 列表 | [Light](figma/screenA3ProjectListLight.png) (`39:21028`) | [Dark](figma/screenA3ProjectListDark.png) (`39:15230`) |
| A4 · 新建项目 | [Light](figma/screenA4NewProjectLight.png) (`39:21204`) | [Dark](figma/screenA4NewProjectDark.png) (`39:15515`) |
| A5 · 欢迎 | [Light](figma/screenA5WelcomeLight.png) (`39:21372`) | [Dark](figma/screenA5WelcomeDark.png) (`39:15658`) |
| A6 · 项目 · 空状态 | [Light](figma/screenA6EmptyProjectsLight.png) (`39:21437`) | [Dark](figma/screenA6EmptyProjectsDark.png) (`39:15837`) |
| A7 · 全局命令面板 | [Light](figma/screenA7GlobalCommandLight.png) (`39:21527`) | [Dark](figma/screenA7GlobalCommandDark.png) (`39:16025`) |
| A8 · 项目 · 文件夹已有内容 | [Light](figma/screenA8ExistingFolderLight.png) (`41:29140`) | [Dark](figma/screenA8ExistingFolderDark.png) (`40:28599`) |
| B1 · 工作区 · 画布 + AI 助手 | [Light](figma/screenB1WorkspaceLight.png) (`39:20219`) | [Dark](figma/screenB1WorkspaceDark.png) (`34:14284`) |
| B2 · 工作区 · 添加节点 | [Light](figma/screenB2AddNodeLight.png) (`39:21744`) | [Dark](figma/screenB2AddNodeDark.png) (`37:14669`) |
| B3 · 工作区 · 运行结果待核对 | [Light](figma/screenB3ReviewRunLight.png) (`41:30359`) | [Dark](figma/screenB3ReviewRunDark.png) (`41:29511`) |
| C1 · 文档 · 富文本 | [Light](figma/screenC1RichTextLight.png) (`39:22058`) | [Dark](figma/screenC1RichTextDark.png) (`39:16243`) |
| C2 · 文档与画布分栏 | [Light](figma/screenC2DocumentSplitLight.png) (`39:22193`) | [Dark](figma/screenC2DocumentSplitDark.png) (`39:16476`) |
| C3 · 文档 · 保存冲突 | [Light](figma/screenC3SaveConflictLight.png) (`39:22445`) | [Dark](figma/screenC3SaveConflictDark.png) (`39:16801`) |
| C4 · 素材库 | [Light](figma/screenC4AssetLibraryLight.png) (`39:22712`) | [Dark](figma/screenC4AssetLibraryDark.png) (`39:17051`) |
| C5 · 素材预览 · 图像 | [Light](figma/screenC5ImagePreviewLight.png) (`39:22876`) | [Dark](figma/screenC5ImagePreviewDark.png) (`39:17346`) |
| C6 · 素材预览 · 视频 | [Light](figma/screenC6VideoPreviewLight.png) (`39:23062`) | [Dark](figma/screenC6VideoPreviewDark.png) (`39:17532`) |
| C7 · 素材拖入画布 | [Light](figma/screenC7DragAssetLight.png) (`39:23245`) | [Dark](figma/screenC7DragAssetDark.png) (`39:19456`) |
| C8 · 文档 · 确认覆盖磁盘版本 | [Light](figma/screenC8OverwriteDocumentLight.png) (`41:29913`) | [Dark](figma/screenC8OverwriteDocumentDark.png) (`41:28714`) |
| C9 · 素材 · 已添加到画布 | [Light](figma/screenC9AssetAddedLight.png) (`41:31402`) | [Dark](figma/screenC9AssetAddedDark.png) (`41:30805`) |
| C10 · 文档 · 已保存 | [Light](figma/screenC10DocumentSavedLight.png) (`41:31743`) | [Dark](figma/screenC10DocumentSavedDark.png) (`41:31146`) |
| C11 · 文档分栏 · 磁盘版本已载入 | [Light](figma/screenC11DiskVersionLoadedLight.png) (`41:32315`) | [Dark](figma/screenC11DiskVersionLoadedDark.png) (`41:31999`) |
| D1 · 设置 · 文字模型总览 | [Light](figma/screenD1ModelOverviewLight.png) (`39:23548`) | [Dark](figma/screenD1ModelOverviewDark.png) (`39:17715`) |
| D2 · 设置 · 编辑供应商 | [Light](figma/screenD2EditProviderLight.png) (`39:23662`) | [Dark](figma/screenD2EditProviderDark.png) (`39:17982`) |
| D3 · 设置 · 编辑模型 | [Light](figma/screenD3EditModelLight.png) (`39:23809`) | [Dark](figma/screenD3EditModelDark.png) (`39:18129`) |
| D4 · 设置 · 外观 | [Light](figma/screenD4AppearanceLight.png) (`39:20508`) | [Dark](figma/screenD4AppearanceDark.png) (`39:18279`) |
| D5 · 设置 · 连接器 | [Light](figma/screenD5ConnectorsLight.png) (`39:23959`) | [Dark](figma/screenD5ConnectorsDark.png) (`39:18626`) |
| D6 · 设置 · 日志与诊断 | [Light](figma/screenD6DiagnosticsLight.png) (`39:24055`) | [Dark](figma/screenD6DiagnosticsDark.png) (`39:19021`) |
| D7 · 设置 · 导出诊断包 | [Light](figma/screenD7ExportDiagnosticsLight.png) (`39:24174`) | [Dark](figma/screenD7ExportDiagnosticsDark.png) (`39:19286`) |
| D8 · 设置 · 诊断包已导出 | [Light](figma/screenD8DiagnosticsExportedLight.png) (`39:24316`) | [Dark](figma/screenD8DiagnosticsExportedDark.png) (`39:19732`) |
| D9 · 设置 · 添加 MCP 服务器 | [Light](figma/screenD9AddMcpServerLight.png) (`39:24446`) | [Dark](figma/screenD9AddMcpServerDark.png) (`39:19864`) |
| D10 · 设置 · 获取模型列表失败 | [Light](figma/screenD10ModelFetchFailedLight.png) (`41:30226`) | [Dark](figma/screenD10ModelFetchFailedDark.png) (`41:29356`) |
| D11 · 设置 · 模型列表已获取 | [Light](figma/screenD11ModelsFetchedLight.png) (`41:32740`) | [Dark](figma/screenD11ModelsFetchedDark.png) (`41:32631`) |
| D12 · 设置 · 文字模型 | [Light](figma/screenD12TextModelsLight.png) (`45:37796`) | [Dark](figma/screenD12TextModelsDark.png) (`45:37417`) |
| D13 · 设置 · 媒体模型 | [Light](figma/screenD13MediaModelsLight.png) (`45:37963`) | [Dark](figma/screenD13MediaModelsDark.png) (`45:37596`) |
| D14 · 设置 · 文字模型 · 编辑 V3 | [Light](figma/screenD14EditDeepSeekV3Light.png) (`45:41759`) | [Dark](figma/screenD14EditDeepSeekV3Dark.png) (`45:41283`) |
| D15 · 设置 · 文字模型 · DeepSeek Flash | [Light](figma/screenD15DeepSeekFlashLight.png) (`45:39732`) | [Dark](figma/screenD15DeepSeekFlashDark.png) (`45:38181`) |
| D16 · 设置 · 文字模型 · 已保存 | [Light](figma/screenD16TextModelSavedLight.png) (`45:39899`) | [Dark](figma/screenD16TextModelSavedDark.png) (`45:38348`) |
| D17 · 设置 · 媒体模型 · 图像 | [Light](figma/screenD17ImageModelsLight.png) (`45:40067`) | [Dark](figma/screenD17ImageModelsDark.png) (`45:38516`) |
| D18 · 设置 · 媒体模型 · 视频 | [Light](figma/screenD18VideoModelsLight.png) (`45:40228`) | [Dark](figma/screenD18VideoModelsDark.png) (`45:38677`) |
| D19 · 设置 · 媒体模型 · 音频 | [Light](figma/screenD19AudioModelsLight.png) (`45:40398`) | [Dark](figma/screenD19AudioModelsDark.png) (`45:38847`) |
| D20 · 设置 · 媒体模型 · 配置视频供应商 | [Light](figma/screenD20ConfigureVideoProviderLight.png) (`45:42001`) | [Dark](figma/screenD20ConfigureVideoProviderDark.png) (`45:41525`) |
| D21 · 设置 · 媒体模型 · 视频已配置 | [Light](figma/screenD21VideoConfiguredLight.png) (`45:40559`) | [Dark](figma/screenD21VideoConfiguredDark.png) (`45:39008`) |
| D22 · 设置 · 媒体模型 · 图像详情 | [Light](figma/screenD22ImageModelDetailsLight.png) (`45:40730`) | [Dark](figma/screenD22ImageModelDetailsDark.png) (`45:39179`) |
| D23 · 设置 · 媒体模型 · 音频详情 | [Light](figma/screenD23AudioModelDetailsLight.png) (`45:40911`) | [Dark](figma/screenD23AudioModelDetailsDark.png) (`45:39360`) |
| D24 · 设置 · 文字模型 · 编辑 Flash | [Light](figma/screenD24EditDeepSeekFlashLight.png) (`45:41880`) | [Dark](figma/screenD24EditDeepSeekFlashDark.png) (`45:41404`) |
| D25 · 设置 · 媒体模型 · 全部（已配置） | [Light](figma/screenD25AllMediaConfiguredLight.png) (`45:41092`) | [Dark](figma/screenD25AllMediaConfiguredDark.png) (`45:39541`) |
| D26 · 设置 · 媒体模型 · 配置供应商 | [Light](figma/screenD26ConfigureMediaProviderLight.png) (`45:42116`) | [Dark](figma/screenD26ConfigureMediaProviderDark.png) (`45:41640`) |
| D27 · 设置 · 文字模型 · OpenRouter | [Light](figma/screenD27OpenRouterModelsLight.png) (`49:45917`) | [Dark](figma/screenD27OpenRouterModelsDark.png) (`49:45352`) |
| D28 · 设置 · 媒体模型 · OpenAI | [Light](figma/screenD28OpenAiMediaLight.png) (`49:46072`) | [Dark](figma/screenD28OpenAiMediaDark.png) (`49:45507`) |
| D29 · 设置 · 媒体模型 · Colab | [Light](figma/screenD29ColabMediaLight.png) (`49:46160`) | [Dark](figma/screenD29ColabMediaDark.png) (`49:45595`) |
| D30 · 设置 · 媒体模型 · MiniMax | [Light](figma/screenD30MiniMaxMediaLight.png) (`49:46251`) | [Dark](figma/screenD30MiniMaxMediaDark.png) (`49:45686`) |
| D31 · 设置 · 媒体模型 · Colab 已配置 | [Light](figma/screenD31ColabConfiguredLight.png) (`49:46339`) | [Dark](figma/screenD31ColabConfiguredDark.png) (`49:45774`) |
| D32 · 设置 · 媒体模型 · 配置 Colab | [Light](figma/screenD32ConfigureColabLight.png) (`49:47376`) | [Dark](figma/screenD32ConfigureColabDark.png) (`49:46686`) |
| D33 · 设置 · 文字模型 · 配置 OpenRouter | [Light](figma/screenD33ConfigureOpenRouterLight.png) (`49:47484`) | [Dark](figma/screenD33ConfigureOpenRouterDark.png) (`49:46794`) |
| D35 · 设置 · 媒体模型 · 配置 OpenAI | [Light](figma/screenD35ConfigureOpenAiLight.png) (`49:47652`) | [Dark](figma/screenD35ConfigureOpenAiDark.png) (`49:46962`) |
| D36 · 设置 · 媒体模型 · 配置 MiniMax | [Light](figma/screenD36ConfigureMiniMaxLight.png) (`49:47757`) | [Dark](figma/screenD36ConfigureMiniMaxDark.png) (`49:47067`) |
| D37 · 设置 · 文字模型 · 编辑 OpenRouter 模型 | [Light](figma/screenD37EditOpenRouterModelLight.png) (`49:48851`) | [Dark](figma/screenD37EditOpenRouterModelDark.png) (`49:47862`) |
