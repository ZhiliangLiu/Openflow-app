# `theme`

> 优先级：P1　负责 agent：未分配　类型：library（视觉基础设施）　位置：`library/theme/`

## 职责

`theme` 是桌面界面唯一的外观来源。`ui`、[node-graph](node-graph.md)、[rich-text](rich-text.md) 及以后的独立窗口都从它取值，不各自定义颜色、圆角或阴影。

- **视觉风格（style）**：`StyleTheme::Precision` 与 `StyleTheme::Tactile`，各自给出一套 `StyleTokens`：圆角、边框、间距、密度、字号、投影、顶部内高光、背景模糊、画布网格。风格不含色值。
- **调色板（palette）**：`ColorPalette` 只用语义色令牌 `ColorTokens` 表达，每套同时提供 Light 与 Dark。内置 Graphite、Paper、Tide 三套；外部调色板可从 JSON 或 TOML 加载。
- **明暗模式（appearance）**：`AppearanceMode::{System, Light, Dark}`，结合系统外观解析为 `ResolvedMode::{Light, Dark}`。
- **合成**：由 `(StyleTokens, ColorPalette, ResolvedMode)` 合成不可变的 `AppTheme`，作为 GPUI 全局状态挂载。
- **偏好**：可序列化的 `ThemePreference`，供 `ui` 经 `app` 保存。
- **组件库桥接**：把 `AppTheme` 投影到 GPUI Kit 的 `Theme`，使标准组件与自绘的画布、对话和文档控件一致。
- **设计稿对齐**：Figma 变量名与令牌字段名一一对应（见[令牌命名](#令牌命名)）。

任意风格可与任意调色板、任意明暗模式组合，内置组合数为 2 × 3 × 2 = 12。两套风格共用同一布局骨架：切换风格只改变令牌取值，不改变组件的元素结构。

## master 现状（不迁移，重新设计）

`master` 没有主题模块，外观由 Element Plus 的 CSS 变量和少量设置项驱动。本模块只继承这些设置项的语义，令牌体系重新设计。

| 路径与符号 | 行为 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/web/src/stores/settings.ts` 中 `defaultUiSettings`、`uiSettings`（约第 49–58 行） | `ui.theme` 取 `"light"`、`"dark"`、`"system"`，其他值回落为 `"dark"`；`ui.primaryColor` 须匹配 `#rrggbb`，否则回落为 `#409eff`；`ui.radius` 夹在 0–16，默认 8；`ui.fontScale` 夹在 85–125，默认 100 | `ui.theme` → `appearance`，缺省为 `Dark`；`ui.primaryColor` → 强调色覆盖；`ui.fontScale` 由 `ui` 作用于 rem 基准 | `ui.radius`：圆角由风格决定，不再提供单值覆盖；`ui.mobileScale`：移动端不迁移 |
| `apps/web/src/lib/appearance.ts` 中 `registerAppearance` | `system` 跟随 `prefers-color-scheme` 并监听变化；强调色的浅色阶与深色阶由 `color-mix` 与 `#141414`（暗）或 `#fff`（亮）混合得到；把背景色与文字色同步给宿主窗口 | 系统外观变化时重新解析；覆盖强调色时派生 `accent/hover`、`accent/subtle`、`accent/text` | Element Plus 变量名、Electrobun 宿主消息 |
| `apps/web/src/stores/settings.ts` 中 `canvasEdgeColorMode`、`canvasEdgeColor`（约第 86–87 行） | 连线着色取 `"theme"`（默认）、`"none"`、`"custom"`，自定义色须为 `#rrggbb` | 语义由 `ui` 与画布视图实现：`"theme"` 使用 `canvas/edge` 与 `canvas/edge_active` | 无 |
| `apps/web/src/main.ts` 第 18 行 | 启动时按系统外观切换 `dark` 类 | 首帧前解析 `ResolvedMode`，避免闪烁 | DOM 类名 |
| `apps/web/src/pages/workspace/panels/document/theme.ts` | dockview 面板的亮色主题包装 | 无 | 全部：面板由 GPUI 绘制 |

旧设置键的读写归 `ui`，见[对其他模块的要求](#对其他模块的要求)。

## 边界（不做什么）

- 不读写设置文件，不知道 `settings.json` 的键名；`ui` 读取旧键并构造 `ThemePreference`，经 `app` 保存。
- 不读文件系统：外部调色板以字节或字符串传入，文件发现与读取由 `ui` 经 `app` 完成。
- 不绘制任何控件，不提供组件。组件来自 GPUI Kit 或各控件包，它们只读取 `AppTheme`。
- 不管理字体加载、本地化文本或图标。
- 不包含 Openflow 名称、数据格式或产品概念，符合 [`library/` 规则](../AGENTS.md#工作区布局与依赖规则) 第 6 条。

## 允许的依赖

内部：无。`library/node-graph` 与 `library/rich-text` 依赖本包（`library/` 包之间的依赖不受第 6 条限制）。

| 用途 | 选型 | 说明 |
|---|---|---|
| GPUI 与组件库 | 与 [ui](ui.md) 同源的 GPUI Kit，GPUI 类型经其再导出 | `Hsla`、`Pixels`、`Global` 与 Kit 的 `Theme`、`ThemeMode` 都来自同一源，不另加 `gpui` 依赖 |
| 序列化 | `serde` | `ThemePreference` |
| 外部调色板解析 | `serde_json`、`toml` | 仅用于 `ThemeRegistry::load_palette` |
| 错误派生 | `thiserror` | `PaletteError` 的 `std::error::Error` 实现 |
| 日志 | `tracing` | 见[设计](#日志与横切要求) |

## 设计

### 三层模型

```mermaid
flowchart LR
  P[ThemePreference] -->|style| S[StyleTokens]
  P -->|palette| C[ColorPalette]
  P -->|appearance + 系统外观| M[ResolvedMode]
  C --> CT[ColorTokens light/dark]
  S --> T[AppTheme]
  CT --> T
  M --> T
  T --> G[GPUI Global]
  T --> K[GPUI Kit Theme]
```

三层互不引用：`StyleTokens` 不含颜色，`ColorTokens` 不含几何或阴影参数。阴影与高光的**参数**（模糊、偏移、扩散）属于风格，**颜色**（`effect/shadow`、`effect/highlight`）属于调色板，因此任意调色板都能套用到两套风格上。

`AppTheme` 构造后不可变。偏好变化或系统外观变化时，`ui` 用 `AppTheme::resolve` 生成新值，整体替换全局状态并刷新 Kit 主题，再通知窗口重绘。解析只做查表和少量颜色运算，不分配大对象，可在 UI 线程完成。

### 两套视觉风格

两套风格共用同一套布局骨架，差异只在令牌值：

- **Precision（精密扁平）**：表面扁平，面板之间无间隙，靠 1px 分隔线和细边框划分层级；圆角 4–6px；只有浮层带投影；控件密度高，状态反馈只改变填充色。
- **Tactile（轻触觉悬浮）**：去掉硬分隔线，侧栏、浮层、节点表现为悬浮卡片；圆角 8–14px；面板之间留 8px 间隙；用柔和投影与 1px 顶部内高光建立景深，浮层叠加背景模糊；控件带微渐变与按压位移。

#### 数值对照

下表与 `Style` 集合中的变量一一对应。`radius/full` 用于胶囊形标签与开关；`border/divider_width` 为 0 表示不画面板内分隔线；`border/panel_outline` 是面板非相邻边的描边宽度（Precision 面板贴窗口边缘，不描外框）；`radius/panel` 是侧栏、顶栏、对话面板等大面板的圆角；`elevation/*` 与 `highlight/offset_y` 是投影样式的参数。

| Figma 变量（`Style`） | Rust 字段 | Precision | Tactile |
|---|---|---|---|
| `radius/xs` | `style.radius.xs` | 2 | 6 |
| `radius/sm` | `style.radius.sm` | 4 | 8 |
| `radius/md` | `style.radius.md` | 6 | 10 |
| `radius/lg` | `style.radius.lg` | 6 | 14 |
| `radius/full` | `style.radius.full` | 999 | 999 |
| `radius/panel` | `style.radius.panel` | 0 | 14 |
| `border/width` | `style.border.width` | 1 | 1 |
| `border/divider_width` | `style.border.divider_width` | 1 | 0 |
| `border/control_width` | `style.border.control_width` | 1 | 0 |
| `border/panel_outline` | `style.border.panel_outline` | 0 | 1 |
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
| `canvas/grid_dot` | `style.canvas.grid_dot` | 2 | 2 |
| `canvas/edge_width` | `style.canvas.edge_width` | 1.5 | 2 |
| `canvas/edge_active_width` | `style.canvas.edge_active_width` | 2 | 2.5 |

#### 规则对照

| 项 | Precision | Tactile |
|---|---|---|
| 边框 | 面板、输入框、节点均为 1px `border/default`；相邻面板只在相接的一侧画 1px `border/default`，不画外框 | 面板四周 1px `border/default`（`border/panel_outline`），在暗色模式下投影较弱时仍能分辨卡片边缘；次按钮不画边框（`border/control_width` 为 0），面板内不画分隔线 |
| 投影 | 面板与节点无投影；浮层用 `elevation/popover`（4px 偏移、16px 模糊） | 面板 `elevation/panel`，节点 `elevation/node`，浮层 `elevation/popover`（16px 偏移、40px 模糊） |
| 顶部内高光 | 无（`highlight/offset_y` 为 0） | 面板、节点、浮层、按钮内侧顶边 1px `effect/highlight` |
| 材质 | 不透明表面 | 浮层表面不透明度 0.92，叠加 `material/backdrop_blur`（24px）背景模糊；GPU 不支持时退回不透明 |
| 面板间距与密度 | 面板紧贴（`space/panel_gap` 0），控件取尺寸档 sm（高 24px），行高 24px，正文 14px、辅助文字 12px | 面板间隔 8px 并距窗口边缘 8px，控件取尺寸档 md（高 32px），行高 32px，正文 14px、辅助文字 12px |
| 画布底纹 | 16px 点阵（`canvas/grid_size`），点径 2px（`canvas/grid_dot`），颜色 `canvas/grid` | 24px 点阵，点径 2px，颜色 `canvas/grid` |
| 连线 | 1.5px（`canvas/edge_width`）`canvas/edge`，选中或运行中 2px（`canvas/edge_active_width`）`canvas/edge_active` | 2px `canvas/edge`，选中或运行中 2.5px `canvas/edge_active` |

#### 尺寸档

控件尺寸沿用 GPUI Kit 的 `Size`（`xs`、`sm`、`md`、`lg`），数值在 rem = 16px 下取自 `gpui-component` 0.12 的 `sizing.rs`、`button.rs`、`switch.rs`、`checkbox.rs`、`tag.rs`。尺寸档与风格无关；风格只决定默认档：Precision 为 `sm`，Tactile 为 `md`。`space/control_height` 与 `space/row_height` 等于默认档的高度，供自绘控件对齐。`ui` 创建 Kit 组件时用 `Sizable::with_size(theme.style.default_size)`，不在调用处写死档位。

| Figma 变量（`Size`） | xs | sm | md | lg | Kit 来源 |
|---|---|---|---|---|---|
| `<tier>/button_height` | 20 | 24 | 32 | 32 | `Button`：Large 与 Medium 同高，只加大内边距与字号 |
| `<tier>/input_height` | 20 | 24 | 32 | 44 | `StyleSized::input_h` |
| `<tier>/text`、`<tier>/button_text` | 12 | 14 | 14 | 16 | `input_text_size`、`button_text_size` |
| `<tier>/button_padding_x` | 4 | 8 | 10 | 12 | `Button` 的 `px_1`…`px_3` |
| `<tier>/input_padding_x` | 4 | 8 | 10 | 12 | `Size::input_px` |
| `<tier>/gap` | 4 | 4 | 8 | 8 | `Button` 内部间距 |
| `<tier>/switch_width` × `switch_height` | 28 × 16 | 28 × 16 | 36 × 20 | 44 × 24 | `Switch` |
| `<tier>/checkbox` | 12 | 14 | 16 | 18 | `Checkbox` |
| `<tier>/tag_text` | 10 | 10 | 12 | 14 | `Tag` |
| `<tier>/list_row_height` | 20 | 24 | 28 | 40 | `list_size` |
| `<tier>/table_row_height` | 26 | 30 | 32 | 40 | `Size::table_row_height` |
| `<tier>/tab_height` | 20 | 24 | 32 | 36 | `TabVariant::height`（Segmented、Pill 等） |
| `<tier>/tab_underline_height` | 26 | 30 | 36 | 44 | `TabVariant::height`（Underline） |

`Size` 集合不带风格或配色前缀，改绑脚本不改动它。Kit 升级时按上述源文件复核这些数值。

#### 控件状态

| 状态 | Precision | Tactile |
|---|---|---|
| 默认 | 主按钮填充 `accent/default`；次按钮 `surface/panel` 加 1px `border/default` | 主按钮填充 `accent/default` 叠加自上而下的微渐变（顶端混入 `effect/highlight`）、`elevation/control` 与顶部内高光；次按钮 `surface/raised` 加 `elevation/control` |
| 悬停 | 主按钮 `accent/hover`；次按钮叠加 `state/hover` | 同左，投影不变 |
| 激活（按下） | 主按钮 `accent/hover` 叠加 `state/pressed` | 同左，去掉投影与高光，内容下移 0.5px |
| 禁用 | 不透明度 0.45，不响应悬停 | 同左，同时去掉投影与渐变 |
| 焦点 | 2px `border/focus` 外环，偏移 1px | 3px `border/focus` 外环，偏移 2px，圆角随控件 |
| 选中（列表、节点） | 填充 `state/selected`，节点边框换为 `canvas/edge_active` | 同左，节点投影保持 |

微渐变、按压位移与半透明浮层由代码根据 `accent/*`、`surface/*`、`effect/highlight` 与 `material/backdrop_blur` 计算；Figma 中以投影样式近似表达。

### 调色板

三套内置调色板的定位：

| id | 名称 | 定位 |
|---|---|---|
| `graphite` | Graphite | 零彩度中性灰，用于对色彩敏感的媒体预览与画布；表面与文字不带色偏，强调色为克制的蓝 |
| `paper` | Paper | 暖调纸感、低眩光，用于长文本阅读与夜间使用；暗色文字为米白而非纯白，强调色为赭红 |
| `tide` | Tide | 冷调石板灰配靛紫品牌强调色，用于需要品牌感的默认工作区 |

暗色模式的最深表面为 `#161616`、`#1B1815`、`#0E1320`，不使用纯黑 `#000000`；表面按 `canvas` → `sunken` → `panel` → `node` → `raised` 的次序提亮（浅色下相邻层级可同色），使层级在暗色下依旧可辨。`surface/scrim`、`accent/subtle`、`state/*`、`effect/*` 带透明度，其余为不透明色。

#### 语义色

##### Graphite

| Figma 变量（`Color`） | Rust 字段 | Light | Dark |
|---|---|---|---|
| `surface/canvas` | `colors.surface.canvas` | `#F3F3F3` | `#161616` |
| `surface/panel` | `colors.surface.panel` | `#FFFFFF` | `#1E1E1E` |
| `surface/sunken` | `colors.surface.sunken` | `#F7F7F7` | `#191919` |
| `surface/raised` | `colors.surface.raised` | `#FFFFFF` | `#262626` |
| `surface/node` | `colors.surface.node` | `#FFFFFF` | `#242424` |
| `surface/scrim` | `colors.surface.scrim` | `#00000052` | `#00000080` |
| `text/primary` | `colors.text.primary` | `#1A1A1A` | `#EDEDED` |
| `text/secondary` | `colors.text.secondary` | `#525252` | `#A8A8A8` |
| `text/muted` | `colors.text.muted` | `#6B6B6B` | `#8F8F8F` |
| `text/on_accent` | `colors.text.on_accent` | `#FFFFFF` | `#FFFFFF` |
| `border/default` | `colors.border.default` | `#E0E0E0` | `#333333` |
| `border/subtle` | `colors.border.subtle` | `#EBEBEB` | `#2A2A2A` |
| `border/focus` | `colors.border.focus` | `#2563EB` | `#5B9BFF` |
| `accent/default` | `colors.accent.default` | `#2563EB` | `#2F6FEB` |
| `accent/hover` | `colors.accent.hover` | `#1D4ED8` | `#2563D9` |
| `accent/subtle` | `colors.accent.subtle` | `#2563EB1A` | `#3B82F629` |
| `accent/text` | `colors.accent.text` | `#1D4ED8` | `#7DB1FF` |
| `state/hover` | `colors.state.hover` | `#0000000A` | `#FFFFFF0D` |
| `state/pressed` | `colors.state.pressed` | `#00000014` | `#FFFFFF1A` |
| `state/selected` | `colors.state.selected` | `#2563EB1F` | `#3B82F633` |
| `status/success` | `colors.status.success` | `#15803D` | `#4ADE80` |
| `status/warning` | `colors.status.warning` | `#B45309` | `#FBBF24` |
| `status/danger` | `colors.status.danger` | `#C81E1E` | `#F87171` |
| `status/info` | `colors.status.info` | `#2563EB` | `#60A5FA` |
| `canvas/grid` | `colors.canvas.grid` | `#DADADA` | `#262626` |
| `canvas/edge` | `colors.canvas.edge` | `#8A8A8A` | `#6E6E6E` |
| `canvas/edge_active` | `colors.canvas.edge_active` | `#2563EB` | `#5B9BFF` |
| `canvas/port` | `colors.canvas.port` | `#737373` | `#8F8F8F` |
| `effect/shadow` | `colors.effect.shadow` | `#0000001F` | `#00000099` |
| `effect/highlight` | `colors.effect.highlight` | `#FFFFFFB3` | `#FFFFFF14` |

##### Paper

| Figma 变量（`Color`） | Rust 字段 | Light | Dark |
|---|---|---|---|
| `surface/canvas` | `colors.surface.canvas` | `#F3EEE4` | `#1B1815` |
| `surface/panel` | `colors.surface.panel` | `#FBF8F2` | `#23201C` |
| `surface/sunken` | `colors.surface.sunken` | `#F5F0E6` | `#1E1B18` |
| `surface/raised` | `colors.surface.raised` | `#FFFDF8` | `#2C2823` |
| `surface/node` | `colors.surface.node` | `#FFFDF8` | `#2A2622` |
| `surface/scrim` | `colors.surface.scrim` | `#2B231A52` | `#0000008C` |
| `text/primary` | `colors.text.primary` | `#2B2520` | `#EAE3D6` |
| `text/secondary` | `colors.text.secondary` | `#5E554B` | `#B5AB9C` |
| `text/muted` | `colors.text.muted` | `#73685B` | `#998F80` |
| `text/on_accent` | `colors.text.on_accent` | `#FFFFFF` | `#1B1815` |
| `border/default` | `colors.border.default` | `#E3DACB` | `#3A342D` |
| `border/subtle` | `colors.border.subtle` | `#ECE5D8` | `#2F2A25` |
| `border/focus` | `colors.border.focus` | `#B4532A` | `#E39C73` |
| `accent/default` | `colors.accent.default` | `#B4532A` | `#D98B5F` |
| `accent/hover` | `colors.accent.hover` | `#9A4522` | `#E39C73` |
| `accent/subtle` | `colors.accent.subtle` | `#B4532A1A` | `#D98B5F24` |
| `accent/text` | `colors.accent.text` | `#9A4522` | `#E6A27C` |
| `state/hover` | `colors.state.hover` | `#2B23140A` | `#FFF6E60D` |
| `state/pressed` | `colors.state.pressed` | `#2B231414` | `#FFF6E61A` |
| `state/selected` | `colors.state.selected` | `#B4532A1F` | `#D98B5F33` |
| `status/success` | `colors.status.success` | `#367033` | `#8BC48A` |
| `status/warning` | `colors.status.warning` | `#975A06` | `#E0B35A` |
| `status/danger` | `colors.status.danger` | `#B42318` | `#EF8A7A` |
| `status/info` | `colors.status.info` | `#2F6B9A` | `#8DB8DB` |
| `canvas/grid` | `colors.canvas.grid` | `#E2D9C9` | `#2A2622` |
| `canvas/edge` | `colors.canvas.edge` | `#8F8170` | `#75695C` |
| `canvas/edge_active` | `colors.canvas.edge_active` | `#B4532A` | `#E39C73` |
| `canvas/port` | `colors.canvas.port` | `#73685B` | `#998F80` |
| `effect/shadow` | `colors.effect.shadow` | `#3A2A1424` | `#00000099` |
| `effect/highlight` | `colors.effect.highlight` | `#FFFFFFCC` | `#FFF6E61A` |

##### Tide

| Figma 变量（`Color`） | Rust 字段 | Light | Dark |
|---|---|---|---|
| `surface/canvas` | `colors.surface.canvas` | `#EEF2F7` | `#0E1320` |
| `surface/panel` | `colors.surface.panel` | `#F8FAFC` | `#141A29` |
| `surface/sunken` | `colors.surface.sunken` | `#F1F5F9` | `#111725` |
| `surface/raised` | `colors.surface.raised` | `#FFFFFF` | `#1B2234` |
| `surface/node` | `colors.surface.node` | `#FFFFFF` | `#192032` |
| `surface/scrim` | `colors.surface.scrim` | `#0F172A52` | `#0000008C` |
| `text/primary` | `colors.text.primary` | `#0F172A` | `#E6EAF2` |
| `text/secondary` | `colors.text.secondary` | `#475569` | `#A3AEC2` |
| `text/muted` | `colors.text.muted` | `#5F6E82` | `#8592AB` |
| `text/on_accent` | `colors.text.on_accent` | `#FFFFFF` | `#FFFFFF` |
| `border/default` | `colors.border.default` | `#DCE3EC` | `#273047` |
| `border/subtle` | `colors.border.subtle` | `#E7ECF2` | `#1F2739` |
| `border/focus` | `colors.border.focus` | `#5B4FE0` | `#A6A0FF` |
| `accent/default` | `colors.accent.default` | `#5B4FE0` | `#5F55EA` |
| `accent/hover` | `colors.accent.hover` | `#4A3FCC` | `#5248DB` |
| `accent/subtle` | `colors.accent.subtle` | `#5B4FE01A` | `#7C74FF29` |
| `accent/text` | `colors.accent.text` | `#4A3FCC` | `#A6A0FF` |
| `state/hover` | `colors.state.hover` | `#0F172A0A` | `#C8D2FF0D` |
| `state/pressed` | `colors.state.pressed` | `#0F172A14` | `#C8D2FF1A` |
| `state/selected` | `colors.state.selected` | `#5B4FE01F` | `#7C74FF33` |
| `status/success` | `colors.status.success` | `#0F7B55` | `#34D399` |
| `status/warning` | `colors.status.warning` | `#A84E07` | `#FBBF24` |
| `status/danger` | `colors.status.danger` | `#D02A1E` | `#F87171` |
| `status/info` | `colors.status.info` | `#0B66C2` | `#60A5FA` |
| `canvas/grid` | `colors.canvas.grid` | `#D5DDE8` | `#1A2133` |
| `canvas/edge` | `colors.canvas.edge` | `#7D8DA3` | `#56627E` |
| `canvas/edge_active` | `colors.canvas.edge_active` | `#5B4FE0` | `#A6A0FF` |
| `canvas/port` | `colors.canvas.port` | `#5F6E82` | `#8592AB` |
| `effect/shadow` | `colors.effect.shadow` | `#0F172A1F` | `#00000099` |
| `effect/highlight` | `colors.effect.highlight` | `#FFFFFFB3` | `#C8D2FF14` |

#### 对比度

所有调色板须满足[验收](#验收与测试)中的对比度检查。内置调色板的关键比值：

| 调色板 | 模式 | `text/primary` 对 `surface/panel` | `text/muted` 最低 | `text/on_accent` 对 `accent/default` | `canvas/edge` 对 `surface/canvas` |
|---|---|---|---|---|---|
| Graphite | Light | 17.40 | 4.80 | 5.17 | 3.11 |
| Graphite | Dark | 14.24 | 4.68 | 4.57 | 3.55 |
| Paper | Light | 14.27 | 4.70 | 4.99 | 3.28 |
| Paper | Dark | 12.71 | 4.60 | 6.57 | 3.31 |
| Tide | Light | 17.06 | 4.62 | 5.77 | 3.01 |
| Tide | Dark | 14.40 | 5.05 | 5.28 | 3.04 |

### 强调色覆盖

`ThemePreference::accent_override` 为 `Some(color)` 时，`AppTheme::resolve` 以它替换 `accent/default`，并派生其余强调色：

| 令牌 | 派生规则 |
|---|---|
| `accent/default` | 覆盖色，alpha 设为 1。 |
| `accent/hover` | Light 下与黑色按 80:20 混合，Dark 下与白色按 80:20 混合。 |
| `accent/subtle` | 覆盖色的 alpha 0.10（Light）或 0.16（Dark）。 |
| `accent/text` | 对 `surface/panel`、`surface/canvas`、`surface/node`、`surface/raised`、`surface/sunken` 五个表面都达到 4.5；不足时沿明度方向调整到满足为止。 |
| `text/on_accent` | 在白色、黑色、`surface/canvas`、`surface/panel` 中取对 `accent/default` 与 `accent/hover` 最小对比度最高者，相等取白色。 |
| `border/focus` | 对 `surface/panel`、`surface/sunken` 达到 3；不足时沿明度方向调整到满足为止。 |
| `canvas/edge_active` | 对 `surface/canvas` 达到 3；不足时沿明度方向调整到满足为止。 |
| `state/selected` | 覆盖色，alpha 保留调色板原 `state/selected` 的 alpha。 |

`accent/default` 本身不调整，以保留用户选择的品牌色；派生结果必须满足[对比度](#对比度)全表。焦点环与选中连线允许偏离覆盖色本身，以换取可读性。

### 外部调色板

`ThemeRegistry` 持有内置调色板和外部调色板。外部调色板以 JSON 或 TOML 给出 `id`、`name`、`light`、`dark`；`light`、`dark` 是扁平表，键为令牌名，即 Figma 变量名去掉首段前缀（如 `"surface/canvas": "#F3F3F3"`）。`load_palette` 把它解析为 `ColorPalette`。

- 未知字段忽略，以便新版本的调色板文件在旧版本中仍可加载。
- 缺失令牌或无法解析的颜色返回 `PaletteError`，指明模式与令牌名；不以默认值补齐，避免出现看似可用却不可读的组合。
- 对比度不达标的调色板**拒绝加载**并返回 `PaletteError::Contrast`，列出不达标的令牌对。理由：外部调色板一旦生效会覆盖全部界面，警告不足以防止用户得到不可读的界面；拒绝让作者在加载时就看到原因。
- `id` 与内置调色板重名时拒绝；外部调色板之间重名时，后加载者替换先加载者。

### 令牌命名

Figma 变量名与 Rust 字段一一对应：变量名去掉首段（风格或配色模式名）后，其余 `/` 对应结构体层级，名称段即字段名，全部为 `snake_case`。

Openflow 的 Figma 文件所在套餐每个变量集合只允许一个模式，因此风格与配色模式以变量组前缀表达，而不是集合模式：

| Figma | Rust |
|---|---|
| 集合 `Color`，变量 `<Palette> <Light\|Dark>/<group>/<name>`，如 `Graphite Light/surface/canvas` | 调色板 `graphite` 的 `light` 中 `colors.surface.canvas` |
| 集合 `Style`，变量 `<Precision\|Tactile>/<group>/<name>`，如 `Tactile/radius/md` | `StyleTokens::for_style(StyleTheme::Tactile).radius.md` |
| 集合 `Style`，变量 `<Style>/font/size_md` | `style.font.size_md` |
| 投影样式 `<Style> · <Palette Mode>/elevation/{panel,popover,node,control}` | `AppTheme::shadow(Elevation::Panel)` 等，参数取 `style.elevation.*`，颜色取 `colors.effect.shadow`；每级都叠加顶部内高光，`popover` 另加背景模糊 `style.material.backdrop_blur` |
| 投影样式 `<Style> · <Palette Mode>/highlight/top` | `AppTheme::top_highlight()`，偏移取 `style.highlight.offset_y`，颜色取 `colors.effect.highlight` |

投影样式的模糊、偏移、扩散绑定到 `Style` 变量，颜色绑定到 `Color` 变量。每个预览画板只绑定一组前缀；换成其他组合时，把画板内每个绑定替换为同名令牌在目标前缀下的变量（画板 `03 · Workspace Preview` 旁的说明给出脚本）。Figma 套餐支持多模式后，前缀转为集合模式，令牌名不变。

### 日志与横切要求

| 项 | 处理 |
|---|---|
| 日志 | `debug`：主题解析完成（`style`、`palette`、`mode`）；`warn`：外部调色板被拒绝（`palette_id`、错误类别、不达标对数）、偏好中的调色板 id 未注册而回落。不记录调色板文件路径或内容 |
| i18n | 不产生 UI 字符串。`ui` 本地化 `PaletteError` 各变体，以及风格、调色板、明暗模式的显示名；内置调色板的 `name` 仅作外部调色板缺省显示名 |
| 数据安全 | 不读写用户数据；偏好经 `ui` → `app` → `workspace` 保存 |
| 取消与进度 | 不适用：所有操作为同步短操作 |
| 失败与降级 | 外部调色板失败只影响该调色板；偏好指向不存在的调色板时回落为 `graphite`；背景模糊不可用时浮层退回不透明表面 |
| 性能 | `AppTheme::resolve` 不超过 50µs；`AppTheme` 以 `Arc` 共享，读取不复制；画布逐帧读取令牌不分配 |
| 平台 | macOS 由系统外观通知驱动 `System`；Windows 与 Linux 依赖 GPUI 提供的窗口外观，取不到时按 `Dark` 解析（与 `master` 缺省一致） |
| 安全与隐私 | 外部调色板是不可信输入：限制文件大小 64 KiB，颜色只接受 `#rrggbb` 与 `#rrggbbaa` |

## 契约（Contracts）

### 对外提供

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum StyleTheme { #[default] Precision, Tactile }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppearanceMode { System, Light, #[default] Dark }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolvedMode { Light, Dark }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct ThemePreference {
    pub style: StyleTheme,
    pub palette: PaletteId,
    pub appearance: AppearanceMode,
    pub accent_override: Option<Rgba>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PaletteId(pub String);

impl Default for PaletteId {
    fn default() -> Self {
        PaletteId("graphite".into())
    }
}

#[derive(Clone, Debug)]
pub struct ColorPalette {
    pub id: PaletteId,
    pub name: String,
    pub light: ColorTokens,
    pub dark: ColorTokens,
}

#[derive(Clone, Debug)]
pub struct ColorTokens {
    pub surface: SurfaceColors,
    pub text: TextColors,
    pub border: BorderColors,
    pub accent: AccentColors,
    pub state: StateColors,
    pub status: StatusColors,
    pub canvas: CanvasColors,
    pub effect: EffectColors,
}

#[derive(Clone, Debug)]
pub struct SurfaceColors { pub canvas: Hsla, pub panel: Hsla, pub sunken: Hsla, pub raised: Hsla, pub node: Hsla, pub scrim: Hsla }
#[derive(Clone, Debug)]
pub struct TextColors { pub primary: Hsla, pub secondary: Hsla, pub muted: Hsla, pub on_accent: Hsla }
#[derive(Clone, Debug)]
pub struct BorderColors { pub default: Hsla, pub subtle: Hsla, pub focus: Hsla }
#[derive(Clone, Debug)]
pub struct AccentColors { pub default: Hsla, pub hover: Hsla, pub subtle: Hsla, pub text: Hsla }
#[derive(Clone, Debug)]
pub struct StateColors { pub hover: Hsla, pub pressed: Hsla, pub selected: Hsla }
#[derive(Clone, Debug)]
pub struct StatusColors { pub success: Hsla, pub warning: Hsla, pub danger: Hsla, pub info: Hsla }
#[derive(Clone, Debug)]
pub struct CanvasColors { pub grid: Hsla, pub edge: Hsla, pub edge_active: Hsla, pub port: Hsla }
#[derive(Clone, Debug)]
pub struct EffectColors { pub shadow: Hsla, pub highlight: Hsla }

#[derive(Clone, Debug)]
pub struct StyleTokens {
    pub default_size: gpui_kit::component::Size,
    pub radius: RadiusTokens,
    pub border: BorderTokens,
    pub space: SpaceTokens,
    pub font: FontTokens,
    pub elevation: ElevationTokens,
    pub highlight: HighlightTokens,
    pub material: MaterialTokens,
    pub canvas: CanvasStyleTokens,
}

impl StyleTokens {
    pub fn for_style(style: StyleTheme) -> &'static StyleTokens;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Elevation { Control, Node, Panel, Popover }

#[derive(Clone, Debug)]
pub struct AppTheme {
    pub style_theme: StyleTheme,
    pub palette: PaletteId,
    pub mode: ResolvedMode,
    pub style: StyleTokens,
    pub colors: ColorTokens,
}

impl gpui_kit::Global for AppTheme {}

impl AppTheme {
    pub fn resolve(style: StyleTheme, palette: &ColorPalette, mode: ResolvedMode, accent_override: Option<Rgba>) -> AppTheme;
    pub fn shadow(&self, elevation: Elevation) -> Vec<BoxShadow>;
    pub fn top_highlight(&self) -> Option<BoxShadow>;
}

pub fn install(theme: AppTheme, cx: &mut gpui_kit::App);
pub fn apply_to_kit(theme: &AppTheme, kit: &mut gpui_kit::component::Theme);

impl AppearanceMode {
    pub fn resolve(self, system: Option<ResolvedMode>) -> ResolvedMode;
}

pub struct ThemeRegistry { palettes: Vec<ColorPalette> }

impl ThemeRegistry {
    pub fn with_builtins() -> ThemeRegistry;
    pub fn load_palette(&mut self, source: &str, format: PaletteFormat) -> Result<PaletteId, PaletteError>;
    pub fn palette(&self, id: &PaletteId) -> Option<&ColorPalette>;
    pub fn palettes(&self) -> impl Iterator<Item = &ColorPalette>;
    pub fn resolve(&self, preference: &ThemePreference, system: Option<ResolvedMode>) -> AppTheme;
}

#[derive(Clone, Copy, Debug)]
pub enum PaletteFormat { Json, Toml }

pub fn install(theme: AppTheme, cx: &mut gpui_kit::App);
pub fn apply_to_kit(theme: &AppTheme, kit: &mut gpui_kit::component::Theme);
```

| 项 | 说明 |
|---|---|
| `ThemePreference` | 缺省为 `Precision`、`graphite`、`Dark`、无覆盖；缺失字段取缺省值，未知字段忽略。`accent_override` 序列化为 `#rrggbb`；读取非法颜色时回落为 `None`，其余字段照常读取 |
| `PaletteId` | 内置为 `graphite`、`paper`、`tide` |
| `AppearanceMode::resolve` | `System` 取 `system`，`system` 为 `None` 时为 `Dark` |
| `ThemeRegistry::resolve` | 调色板 id 未注册时使用 `graphite` 并记 `warn`，从不失败 |
| `AppTheme::resolve` | `style` 决定 `StyleTokens::for_style` 与 `style_theme`；`accent_override` 按[强调色覆盖](#强调色覆盖)派生 |
| `AppTheme::shadow` | 返回该层级的投影序列；值为零的投影（如 Precision 的面板）返回空序列 |
| `AppTheme::top_highlight` | `highlight.offset_y` 为 0 时返回 `None` |
| `install` | 依次 `cx.set_global(theme.clone())`、`Theme::change(mode, None, cx)`、`Theme::update(cx, \|kit\| apply_to_kit(&theme, kit))`。调用前须已执行 `gpui_kit::init(cx)`；`ui` 与示例只调用本函数 |
| `apply_to_kit` | 颜色与几何映射见下表；未列出的图表色与基础色保持 Kit 自带值 |

`apply_to_kit` 的完整映射（左列为 Kit 字段，右列为 `AppTheme` 来源）：

| Kit 字段 | 来源 |
|---|---|
| `mode` | `mode` |
| `background` | `surface.canvas` |
| `popover` / `popover_foreground` | `surface.panel` / `text.primary` |
| `foreground` | `text.primary` |
| `muted` / `muted_foreground` | `surface.sunken` / `text.muted` |
| `border` / `input` / `window_border` | `border.default` |
| `primary` / `primary_hover` / `primary_active` | `accent.default` / `accent.hover` / `accent.hover` |
| `primary_foreground` | `text.on_accent` |
| `danger` / `danger_hover` / `danger_active` / `danger_foreground` | `status.danger` / `status.danger` / `status.danger` / `text.on_accent` |
| `success`、`warning`、`info` 及各自 `_hover`、`_active`、`_foreground` | 对应 `status.*` 与 `text.on_accent` |
| `accent` / `accent_foreground` | `accent.subtle` / `text.primary` |
| `secondary` / `secondary_hover` / `secondary_active` / `secondary_foreground` | `surface.raised` / `state.hover` / `state.pressed` / `text.primary` |
| `ring` / `drag_border` | `border.focus` |
| `selection` / `drop_target` / `list_active` / `tab_active` / `table_active` | `state.selected` |
| `caret` | `text.primary` |
| `link` / `link_hover` / `link_active` | `accent.text` / `accent.hover` / `accent.default` |
| `list` / `list_hover` / `list_even` / `list_head` | `surface.panel` / `state.hover` / `surface.sunken` / `surface.raised` |
| `list_active_border` / `table_active_border` | `border.focus` |
| `list_highlight_foreground` | `accent.text` |
| `table` / `table_hover` / `table_even` / `table_head` / `table_foot` | `surface.panel` / `state.hover` / `surface.sunken` / `surface.raised` / `surface.sunken` |
| `table_head_foreground` / `table_foot_foreground` | `text.secondary` |
| `table_row_border` | `border.subtle` |
| `tab` / `tab_bar` / `tab_bar_segmented` / `tab_foreground` / `tab_active_foreground` | `surface.panel` / `surface.sunken` / `surface.raised` / `text.secondary` / `text.primary` |
| `sidebar` / `sidebar_border` / `sidebar_foreground` | `surface.panel` / `border.default` / `text.secondary` |
| `sidebar_accent` / `sidebar_accent_foreground` | `state.selected` / `text.primary` |
| `sidebar_primary` / `sidebar_primary_foreground` | `accent.default` / `text.on_accent` |
| `scrollbar` / `scrollbar_thumb` / `scrollbar_thumb_hover` | `surface.sunken` / `border.default` / `text.muted` |
| `button` / `button_hover` / `button_active` / `button_foreground` | `surface.raised` / `state.hover` / `state.pressed` / `text.primary` |
| `button_primary` / `button_primary_hover` / `button_primary_active` / `button_primary_foreground` | `accent.default` / `accent.hover` / `accent.hover` / `text.on_accent` |
| `button_secondary` / `button_secondary_hover` / `button_secondary_active` / `button_secondary_foreground` | `surface.raised` / `state.hover` / `state.pressed` / `text.primary` |
| `button_danger`、`button_success`、`button_warning`、`button_info` 及各自 `_hover`、`_active`、`_foreground` | 对应 `status.*` 与 `text.on_accent` |
| `group_box` / `group_box_foreground` | `surface.panel` / `text.primary` |
| `description_list_label` / `description_list_label_foreground` | `surface.sunken` / `text.secondary` |
| `progress_bar` / `slider_thumb` | `accent.default` |
| `slider_bar` / `switch` / `skeleton` | `border.default` / `surface.sunken` / `surface.sunken` |
| `switch_thumb` | `surface.panel` |
| `title_bar` / `title_bar_border` | `surface.panel` / `border.default` |
| `status_bar` / `status_bar_border` | `surface.sunken` / `border.default` |
| `overlay` | `surface.scrim` |
| `radius` / `radius_lg` | `style.radius.md` / `style.radius.lg` |
| `font_size` | `style.font.size_md` |
| `shadow` / `focus_ring` | `true` |

`Hsla`、`Rgba`、`BoxShadow` 为经 GPUI Kit 再导出的 GPUI 类型。本包是 `library/` 控件基础设施，契约中的 GPUI 类型只在 `ui` 与 `library/` 控件包之间交换，不进入业务 crate。GPUI 0.3.15 的 `Hsla` 与 `Rgba` 自带 serde（写出 `#rrggbbaa`、接受 `#rgb`）；`ThemePreference::accent_override` 仍用本包的十六进制适配器以 `#rrggbb` 读写，以保证偏好格式稳定。

### 令牌结构

`ColorPalette`、`ColorTokens`、`StyleTokens` 及其子结构是封闭值类型：字段公开、不加 `#[non_exhaustive]`、不实现 `Default`。控件包与测试需要构造假值，结构体字面量是契约的一部分。新增字段按稳定性规则只增不删，并在同一变更中更新所有构造点。

### 需要的端口

无。系统外观由调用方读取后以 `Option<ResolvedMode>` 传入，外部调色板以字符串传入。

### 事件与错误

```rust
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PaletteError {
    #[error("palette source is too large")]
    TooLarge,
    #[error("palette source cannot be parsed")]
    Parse,
    #[error("missing token {mode}:{token}")]
    MissingToken { mode: ResolvedMode, token: &'static str },
    #[error("invalid color {mode}:{token}")]
    InvalidColor { mode: ResolvedMode, token: &'static str },
    #[error("palette id is reserved")]
    ReservedId,
    #[error("palette fails contrast checks")]
    Contrast { failures: Vec<ContrastFailure> },
}

pub struct ContrastFailure { pub mode: ResolvedMode, pub foreground: &'static str, pub background: &'static str, pub ratio: f32, pub minimum: f32 }
```

`token`、`foreground`、`background` 取令牌名（如 `text/muted`）。`ui` 把每个变体映射为本地化消息。无事件。

### 数据格式

- **`ThemePreference`**：由 `ui` 写入设置，见[对其他模块的要求](#对其他模块的要求)。字段只增；删除或改名的字段须继续接受旧名。
- **外部调色板**：JSON 或 TOML，字段为 `id`、`name`、`light`、`dark`；`light`、`dark` 是令牌名到颜色的扁平表，颜色为 `#rrggbb` 或 `#rrggbbaa`。规则见[外部调色板](#外部调色板)。

### 并发与线程

全部函数同步、不阻塞。`AppTheme`、`ColorPalette`、`ThemeRegistry` 为 `Send + Sync`；`apply_to_kit` 与设置全局状态在 UI 线程调用。

### 稳定性

令牌只增不删；新增令牌对外部调色板为必填项时，须同时提供由已有令牌派生的缺省值，使旧调色板文件继续可加载。`StyleTheme` 与 `Elevation` 为 `#[non_exhaustive]`。

## 对其他模块的要求

- **`ui`**：
  - 启动时、首帧前用 `ThemeRegistry::resolve` 生成 `AppTheme`，调用 `theme::install` 挂载并投影到 Kit；偏好或系统外观变化时整体重新解析并再次调用 `install`。
  - 读取旧键 `ui.theme` → `appearance`（非法值按 `Dark`），`ui.primaryColor` → `accent_override`（值等于旧缺省 `#409eff` 时视为未覆盖）；新键使用 `ui.theme_style`、`ui.theme_palette`，按 [ui 数据格式](ui.md#数据格式) 规则保留未知键。`ui.radius` 不再读取但保留原值。
  - 连线着色设置 `canvasEdgeColorMode` 为 `"theme"` 时使用 `canvas/edge` 与 `canvas/edge_active`。
  - 不硬编码颜色、圆角与阴影，见 [ui 验收](ui.md#验收与测试)。
- **`node-graph`**：网格间距、点径与连线宽度取 `style.canvas.grid_size`、`style.canvas.grid_dot`、`style.canvas.edge_width`、`style.canvas.edge_active_width`，颜色取 `colors.canvas.*`；节点外观取 `surface.node`、`border.*`、`style.space.node_padding`、`AppTheme::shadow(Elevation::Node)`。逐帧读取全局主题，不缓存副本。
- **`rich-text`**：正文、链接、选区、代码块分别取 `text.*`、`accent.text`、`state.selected`、`surface.sunken`。
- **设计稿**：Figma 文件中的 `Style`、`Color` 集合与投影样式按[令牌命名](#令牌命名)维护；新增令牌时设计稿与代码在同一变更中更新。

## 验收与测试

- **令牌完整性**：6 个调色板模式的令牌数一致，且等于 `ColorTokens` 字段数；`StyleTokens::for_style` 两种风格字段齐全。
- **对比度**：内置调色板与每个外部调色板在两种模式下满足下表；透明前景先与背景合成再计算。

  | 前景 | 背景 | 最低比值 |
  |---|---|---|
  | `text/primary`、`text/secondary`、`text/muted`、`accent/text`、`status/*` | `surface/panel`、`surface/canvas`、`surface/node`、`surface/raised`、`surface/sunken` | 4.5 |
  | `text/on_accent` | `accent/default`、`accent/hover` | 4.5 |
  | `canvas/edge`、`canvas/edge_active` | `surface/canvas` | 3 |
  | `canvas/port` | `surface/node` | 3 |
  | `border/focus` | `surface/panel`、`surface/sunken` | 3 |

- **暗色无纯黑**：Dark 模式下所有不透明 `surface/*` 不为 `#000000`。
- **强调色覆盖**：任取 `#409eff`、`#ffff00`、`#000080` 等覆盖色，派生结果满足上表。
- **偏好兼容**：`ThemePreference` 能反序列化空对象、缺字段对象和带未知字段的对象；未知调色板 id 回落为 `graphite`。
- **外部调色板**：缺令牌、非法颜色、超限大小、保留 id、对比度不达标各返回对应 `PaletteError`；未知字段被忽略。
- **Kit 桥接**：`apply_to_kit` 后 Kit 主题的已映射字段与 `AppTheme` 一致（GPUI `TestAppContext`）。
- **设计稿对齐**：导出 Figma `Style`、`Color` 变量与投影样式名称，按前缀分组并去掉前缀后，每组都与 Rust 字段路径做集合比较，无差异。导出需要连接 Figma，CI 中改为比较仓库内导出的变量清单。
- **旧设置**（`ui` 验收）：`master` 的 `settings.json` 样本中 `ui.theme` 三种取值与 `ui.primaryColor` 正确映射，保存后 `ui.radius` 等旧键原样保留。

## 待定问题

- **外部调色板的位置与发现**（所有者问题）：外部调色板文件放在应用数据目录的哪个子目录、是否在设置界面提供导入。依赖 `ui` 与 `workspace` 的设置布局。建议放在应用数据目录 `themes/`，由 `ui` 经 `app` 列出。
- **字号与 `fontScale`**：`font/size_*` 是否在 `fontScale` 之上再乘以缩放，或改为以 rem 表示。建议令牌以 rem 基准下的像素给出，`ui` 统一缩放 rem 基准。
- **规则值没有令牌**：焦点环宽度与偏移、禁用不透明度、按压位移、浮层不透明度都没有 `StyleTokens` 字段，`ui` 需要它们。是否作为新令牌加入契约待定；令牌只增不删。
- **设计稿对齐输入**：仓库内还没有导出的 Figma 变量清单及约定格式，设计稿对齐测试暂不实现。
- **`System` 取不到系统外观**：GPUI 0.3.15 的窗口外观总是有值，`ui` 何时传 `None` 由 `ui` 施工单确定。
