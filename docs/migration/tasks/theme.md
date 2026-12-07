# theme 施工单

## 1. 概览

`theme` 是桌面界面唯一的外观来源：它把视觉风格（`StyleTokens`）、调色板（`ColorPalette` 的 Light 与 Dark 两组 `ColorTokens`）和明暗模式（`ResolvedMode`）合成不可变的 `AppTheme`，作为 GPUI 全局状态挂载，并投影到 GPUI Kit 的组件主题。`ui`、`library/node-graph`、`library/rich-text` 只从这里读取颜色、圆角、间距、字号和投影，不各自定义。接口、数值、契约与验收以 [theme 模块规格](../modules/theme.md) 为准，本文只说明怎么建；规格没有写的内容列在 [§8 待定问题](#8-待定问题)，实施者不得自行补出接口。

本文用到的术语：

| 术语 | 含义 |
|---|---|
| 令牌名 | Figma 变量名去掉首段前缀后的路径，如 `surface/canvas`、`text/muted`。外部调色板文件、对比度规则和 `PaletteError` 都用它指代颜色。 |
| 令牌顺序 | [规格 › 语义色](../modules/theme.md#语义色) 表格自上而下的 30 个令牌名顺序，由 T4 的 `COLOR_TOKEN_NAMES` 固定。 |
| 对比度规则表 | [规格 › 验收与测试](../modules/theme.md#验收与测试) 中“前景、背景、最低比值”三列的表，由 T5 的 `CONTRAST_RULES` 固定。 |
| Kit 主题 | `gpui_kit::component::Theme`（源码 `gpui-component-0.12.0/src/theme/mod.rs` 第 162 行），不是 `gpui_kit::base::Theme`。见 T9 的注意事项。 |

## 2. 实施者规则

1. 在独立 git worktree 中实施，基于 `rust` 分支。只修改本任务“文件”一栏列出的路径；需要改别的文件时停止并上报。
2. 代码中不写任何注释（`//`、`///`、`//!`、`/* */`），TOML 清单也不写 `#` 注释。`#[expect(..., reason = "...")]` 等属性不算注释，但本包不需要任何 lint 抑制。
3. 生产代码禁止 `unwrap()`、`expect()`、`panic!`、`unreachable!`、`todo!`、`unimplemented!`、`unsafe`，以及可能越界的下标（用 `get`、迭代器、`zip`）。测试代码可以用 `unwrap()` 与 `assert!`。
4. 只使用 T1 声明的依赖。不新增依赖，不单独引入 `gpui`、`gpui-pre`、`gpui-component` 或 `gpui-base`：GPUI 类型一律经 `gpui_kit` 导入。
5. `library/` 包不依赖 `logging`、`types` 或 `crates/` 下任何包，直接用 `tracing` 宏（`tracing::debug!`、`tracing::warn!`），使用结构化字段，不覆盖默认 target。不使用 `println!`、`eprintln!`、`dbg!`。
6. 本包不产生界面文案。`PaletteError` 的 `Display` 只输出规格给定的英文短语，不回显输入；界面文案由 `ui` 按 [§7 UI 本地化交接](#ui-本地化交接) 映射。
7. 不读写文件系统，不创建线程或异步运行时。外部调色板以字符串传入。测试中只有 `insta` 写快照。
8. 匹配本包自有枚举时列出全部变体，不写 `_` 分支（测试中的 `matches!` 除外）。
9. 不在本包内 `use gpui_kit::component::*` 或 `use gpui_kit::base::*`：两者导出的 `ColorTokens`、`RadiusTokens`、`Theme` 与本包同名类型冲突。按名字逐个导入。
10. 每项任务完成后运行本任务“完成条件”里的命令。中间任务只要求 `cargo build` 与本任务的测试通过；`cargo clippy -- --deny warnings` 在 §7 最终验收时运行（原因见 §3 的中间警告）。只用 debug 构建，唯一例外是 T7 中带 `--release` 的计时测试。
11. 写代码前用 `git -C <主检出路径> show master:<路径>` 阅读任务列出的 `master` 文件，只读行为，不复制 TypeScript。

## 3. 依赖图与并行

依赖关系：

- T2、T3、T4 需要 T1。
- T5 需要 T1、T2、T4。
- T6 需要 T1、T2。
- T7 需要 T2、T3、T4、T5。
- T8 需要 T4、T5、T6、T7。
- T9 需要 T1（`apply_to_kit` 实现）、T4、T7（测试用真实主题）。
- T10 需要 T8、T9。

| 波次 | 同波可并行 | 开工前须已合入 | 本波交出 |
|---|---|---|---|
| 1 | T1 脚手架与契约类型 | 无 | 根清单的工作区依赖、`Cargo.lock`、crate 清单与根文件、全部契约类型、`apply_to_kit`、各模块的可编译空文件。 |
| 2 | T2 颜色运算、T3 风格令牌、T4 内置调色板 | T1 | `color.rs`、`style.rs`、`palette.rs` 的实现。三者各写一个文件。 |
| 3 | T5 对比度、T6 明暗模式与偏好 | T2、T4 | `contrast.rs`、`appearance.rs` 的实现与 `tests/preference.rs`。 |
| 4 | T7 主题合成 | T3、T5 | `app_theme.rs` 的实现与快照。 |
| 5 | T8 注册表与外部调色板、T9 Kit 投影测试 | T6、T7 | `registry.rs`、`tests/registry.rs`、夹具；`kit.rs` 的测试。 |
| 6 | T10 示例窗口 | T8、T9 | `examples/gallery.rs`。 |

文件归属：每个任务只写它“文件”一栏里的路径。根 `Cargo.toml`、`Cargo.lock`、`library/theme/Cargo.toml`、`library/theme/src/theme.rs`、`library/theme/src/contracts.rs` 只由 T1 修改；`contracts.rs` 用 glob 再导出各模块，后续任务新增的公共项自动导出，不再改它。T1 之后谁需要改这五个文件，停止并上报模块负责人。模块负责人在每波结束时合并本波分支，运行本波各任务的完成条件，T10 合并后由模块负责人运行 [§7 最终验收](#7-最终验收)。

`Cargo.lock` 的串行要求：T1 更新锁文件前先同步 `rust` 分支上最新的 `Cargo.lock`；与其他模块（如 `workspace`、`canvas`）更新锁文件的任务串行，后合入的一方先同步已合入的锁文件。

中间警告：T2、T4、T5 新增的 `pub(crate)` 函数和常量要等后续波次才有调用方。从它们合入到 T8 合入之间，`cargo build -p theme` 可能报 `dead_code` 警告（例如 `color.rs` 的 `mix_srgb` 在 T7 之前、`contrast.rs` 的 `contrast_failures` 在 T8 之前没有非测试调用方）。不得用 `#[allow]`、`#[expect]` 或 `_` 前缀抑制；T8 合入后 `cargo build -p theme` 必须零警告。

### 与 node-graph、rich-text 的衔接

`library/node-graph` 与 `library/rich-text` 的施工单都以**本施工单的 T1** 为前置。T1 是唯一修改根 `Cargo.toml` 的任务：它已把 `gpui-kit`、`theme`、`node-graph`、`rich-text` 及共用的第三方依赖登记在 `[workspace.dependencies]`。那两份施工单只修改自己的 `library/<包>/Cargo.toml`（例如写入 `theme.workspace = true`、`gpui-kit.workspace = true`），不再修改根 `Cargo.toml`；需要根清单中没有的依赖时，停止并上报 theme 模块负责人。

T1 合入后，两包即可依据 T1 定义的类型（`AppTheme`、`ColorTokens`、`StyleTokens`、`Elevation`）编写代码，自建 `ColorTokens` 假值做单元测试。需要真实取值的测试，等对应任务合入；取得真实主题的写法是 `ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)`（T8）。按规格，两包逐帧读取全局 `AppTheme`（`cx.global::<AppTheme>()`），不缓存副本。

| 消费方 | 用途 | 令牌或接口 | 提供任务 |
|---|---|---|---|
| node-graph | 画布网格 | `style.canvas.grid_size`、`style.canvas.grid_dot` | T3 |
| node-graph | 画布网格 | `colors.canvas.grid` | T4 |
| node-graph | 连线 | `colors.canvas.edge`、`colors.canvas.edge_active` | T4；强调色覆盖时 `edge_active` 由 T7 派生 |
| node-graph | 连线宽度 | `style.canvas.edge_width`、`style.canvas.edge_active_width` | T3 |
| node-graph | 端口 | `colors.canvas.port` | T4 |
| node-graph | 节点表面 | `colors.surface.node`、`colors.border.default`、`colors.border.subtle`、`colors.border.focus`、`colors.state.selected` | T4；覆盖时 `border.focus`、`state.selected` 由 T7 派生 |
| node-graph | 节点表面 | `style.space.node_padding`、`style.border.width`、`style.radius.md` | T3 |
| node-graph | 节点表面 | `AppTheme::shadow(Elevation::Node)`（Tactile 下末项为 inset 内高光）、`AppTheme::top_highlight()` | T7 |
| rich-text | 正文 | `colors.text.primary`、`colors.text.secondary`、`colors.text.muted` | T4 |
| rich-text | 正文字号 | `style.font.size_md` | T3 |
| rich-text | 链接 | `colors.accent.text` | T4；覆盖时由 T7 派生 |
| rich-text | 强调与高亮 | `colors.accent.default`、`colors.accent.subtle` | T4；覆盖时由 T7 派生 |
| rich-text | 表格与代码块边框 | `colors.border.default` | T4 |
| rich-text | 选区 | `colors.state.selected` | T4；覆盖时由 T7 派生 |
| rich-text | 代码块 | `colors.surface.sunken` | T4 |
| 两者 | 全局主题类型与 `Global` 实现 | `AppTheme`、`impl gpui_kit::Global for AppTheme` | T1 |
| 两者 | 真实主题 | `ThemeRegistry::with_builtins`、`ThemeRegistry::resolve` | T8 |


## 4. 最终文件树

| 仓库根路径 | 职责 |
|---|---|
| `Cargo.toml` | 工作区：新增 `library/` 三包的路径依赖与共用第三方依赖。 |
| `Cargo.lock` | 记录 T1 新增依赖的解析结果。 |
| `library/theme/Cargo.toml` | crate 清单，库根为 `src/theme.rs`。 |
| `library/theme/src/theme.rs` | 私有模块声明，`pub mod contracts;` 与 `pub use contracts::*;`。 |
| `library/theme/src/contracts.rs` | glob 再导出各模块的公共项，是审阅公共接口的入口。 |
| `library/theme/src/style.rs` | `StyleTheme`、`StyleTokens` 及八个子结构、两套风格的静态取值与 `for_style`。 |
| `library/theme/src/palette.rs` | `PaletteId`、`ColorPalette`、`ColorTokens` 及八个颜色组、令牌顺序、内置三套调色板。 |
| `library/theme/src/color.rs` | crate 内颜色运算：十六进制解析与格式化、对比度、sRGB 混合、明度调整、`accent_override` 的 serde 适配器。 |
| `library/theme/src/contrast.rs` | `ContrastFailure`、对比度规则表与检查函数。 |
| `library/theme/src/appearance.rs` | `AppearanceMode`、`ResolvedMode`、`ThemePreference`。 |
| `library/theme/src/app_theme.rs` | `Elevation`、`AppTheme`、合成、强调色覆盖、投影与顶部内高光。 |
| `library/theme/src/registry.rs` | `ThemeRegistry`、`PaletteFormat`、`PaletteError`、外部调色板加载与偏好解析。 |
| `library/theme/src/kit.rs` | `apply_to_kit` 与 Kit 投影测试。 |
| `library/theme/src/snapshots/` | `insta` 为 `palette.rs`、`app_theme.rs` 单元测试生成的快照，不手改。 |
| `library/theme/tests/style.rs` | 风格令牌的集成测试。 |
| `library/theme/tests/preference.rs` | 明暗解析与 `ThemePreference` 兼容性的集成测试。 |
| `library/theme/tests/registry.rs` | 注册表、外部调色板与偏好解析的集成测试。 |
| `library/theme/tests/snapshots/` | `insta` 为集成测试生成的快照，不手改。 |
| `library/theme/tests/fixtures/palette.json` | 合法外部调色板（JSON），取 Graphite 数值并带未知字段。 |
| `library/theme/tests/fixtures/palette.toml` | 合法外部调色板（TOML），取 Tide 数值并带未知字段。 |
| `library/theme/examples/gallery.rs` | 人工查看两套风格、三套调色板、明暗与跟随系统的窗口示例。 |

## 5. 架构草图

```mermaid
flowchart LR
  pref["appearance.rs<br/>ThemePreference"] --> reg["registry.rs<br/>ThemeRegistry::resolve"]
  sys["调用方读取的系统外观<br/>Option&lt;ResolvedMode&gt;"] --> reg
  style["style.rs<br/>StyleTokens::for_style"] --> reg
  pal["palette.rs<br/>内置调色板"] --> reg
  ext["外部 JSON/TOML 字符串"] --> load["registry.rs<br/>load_palette"]
  load --> con["contrast.rs<br/>contrast_failures"]
  load --> reg
  reg --> app["app_theme.rs<br/>AppTheme::resolve"]
  color["color.rs<br/>颜色运算"] --> app
  color --> con
  color --> load
  app --> global["cx.set_global(AppTheme)"]
  app --> kit["kit.rs<br/>apply_to_kit → Kit Theme"]
```

本包没有端口，也没有假实现与适配器：系统外观和外部调色板都由调用方以值传入（`Option<ResolvedMode>`、`&str`），文件发现与读取归 `ui` 经 `app` 完成。

`ui` 在首帧前读取系统外观，调用 `ThemeRegistry::resolve` 得到 `AppTheme`，`cx.set_global` 挂载，再按 T9 规定的两步顺序刷新 Kit 主题。偏好或系统外观变化时整体重新解析并替换。`library/` 控件包每帧从全局读取 `AppTheme`。三层数据互不引用：`style.rs` 不含颜色，`palette.rs` 不含几何；投影的几何参数取 `StyleTokens`，颜色取 `ColorTokens`，两者只在 `AppTheme` 中相遇。

## 6. 任务

### T1 脚手架与契约类型

- **目的**　一次性固定根清单、锁文件、crate 根、公共再导出和全部跨任务共享的契约类型，使后续任务各写一个文件并行推进，也让 node-graph、rich-text 在本包实现完成前就能依据类型编码。
- **前置**　无。`rust` 分支上 `library/theme/` 尚不存在；`library/node-graph`、`library/rich-text` 已有空 crate。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `Cargo.toml` | 修改 | 在 `[workspace.dependencies]` 末尾（`ui = { path = "crates/ui" }` 之后）追加下方依赖块，其余不变。 |
| `Cargo.lock` | 修改 | 由 cargo 生成，不手改。 |
| `library/theme/Cargo.toml` | 创建 | 完整内容见接口。 |
| `library/theme/src/theme.rs` | 创建 | crate 根。 |
| `library/theme/src/contracts.rs` | 创建 | 公共再导出。 |
| `library/theme/src/style.rs` | 创建 | `StyleTheme`、`StyleTokens` 与八个子结构的定义。 |
| `library/theme/src/palette.rs` | 创建 | `PaletteId`、`ColorPalette`、`ColorTokens` 与八个颜色组的定义。 |
| `library/theme/src/appearance.rs` | 创建 | `AppearanceMode`、`ResolvedMode` 及其 `Display`。 |
| `library/theme/src/app_theme.rs` | 创建 | `Elevation`、`AppTheme` 与 `Global` 实现。 |
| `library/theme/src/contrast.rs` | 创建 | `ContrastFailure`。 |
| `library/theme/src/registry.rs` | 创建 | `PaletteFormat`、`PaletteError`。 |
| `library/theme/src/kit.rs` | 创建 | `apply_to_kit`。 |
| `library/theme/src/color.rs` | 创建 | 空文件。 |

- **接口**

  根 `Cargo.toml` 追加的依赖块（版本于 2026-12-07 在 crates.io 核实；`serde`、`serde_json`、`thiserror`、`tracing`、`insta` 已在锁文件中，分别复用 1.0.229、1.0.154、2.0.21、0.1.44、1.49.0；`toml` 为新增，当日最新为 1.2.3；`markdown`、`html5ever`、`markup5ever_rcdom`、`unicode-segmentation` 供 rich-text 使用，已是 gpui-base 的非可选依赖，不新增包）：

  ```toml
  theme = { path = "library/theme" }
  node-graph = { path = "library/node-graph" }
  rich-text = { path = "library/rich-text" }
  markdown = { version = "=1.0.0", default-features = false }
  html5ever = "=0.27.0"
  markup5ever_rcdom = "=0.3.0"
  unicode-segmentation = "1.12"
  gpui-kit = { version = "=0.12.0", default-features = false, features = ["gpui-pre", "component", "x11"] }
  insta = "1"
  serde = { version = "1", features = ["derive"] }
  serde_json = "1"
  thiserror = "2"
  toml = { version = "1", default-features = false, features = ["std", "serde", "parse"] }
  tracing = "0.1"
  ```

  `library/theme/Cargo.toml` 的完整内容：

  ```toml
  [package]
  name = "theme"
  version.workspace = true
  edition.workspace = true
  license.workspace = true
  publish.workspace = true

  [lib]
  path = "src/theme.rs"

  [dependencies]
  gpui-kit.workspace = true
  serde.workspace = true
  serde_json.workspace = true
  thiserror.workspace = true
  toml.workspace = true
  tracing.workspace = true

  [dev-dependencies]
  gpui-kit = { workspace = true, features = ["test-support"] }
  insta.workspace = true
  ```

  `src/theme.rs` 依次为：`mod app_theme;`、`mod appearance;`、`mod color;`、`mod contrast;`、`mod kit;`、`mod palette;`、`mod registry;`、`mod style;`、`pub mod contracts;`、`pub use contracts::*;`。

  `src/contracts.rs` 只有七行 glob 再导出：`pub use crate::{app_theme::*, appearance::*, contrast::*, kit::*, palette::*, registry::*, style::*};`（可拆成七行）。`color` 不再导出，它只含 crate 内项。

  各文件的类型定义照抄 [规格 › 契约](../modules/theme.md#契约contracts)，并补上编译所需的派生与实现：

  | 文件 | 定义 | 相对规格的补充 |
  |---|---|---|
  | `style.rs` | `StyleTheme`（派生、`#[serde(rename_all = "snake_case")]`、`#[non_exhaustive]`、`#[default] Precision` 照规格）；`StyleTokens` 与 `RadiusTokens`、`BorderTokens`、`SpaceTokens`、`FontTokens`、`ElevationTokens`、`HighlightTokens`、`MaterialTokens`、`CanvasStyleTokens` | 子结构字段见下方草图，全部为 `pub`、类型 `Pixels`。九个结构都派生 `Clone, Debug, PartialEq`（`PartialEq` 供 T7 判定风格，见 [§8 第 3 项](#8-待定问题)）。 |
  | `palette.rs` | `PaletteId`（含 `Default` 为 `graphite`）、`ColorPalette`、`ColorTokens`、`SurfaceColors`、`TextColors`、`BorderColors`、`AccentColors`、`StateColors`、`StatusColors`、`CanvasColors`、`EffectColors` | 九个颜色结构除规格的 `Clone, Debug` 外加派生 `PartialEq`，供测试比较。字段名与类型照规格，颜色类型为 `gpui_kit::Hsla`。 |
  | `appearance.rs` | `AppearanceMode`、`ResolvedMode` | `ResolvedMode` 实现 `std::fmt::Display`：`Light` 写 `light`，`Dark` 写 `dark`。`PaletteError` 的 `#[error("missing token {mode}:{token}")]` 依赖它。 |
  | `app_theme.rs` | `Elevation`、`AppTheme`、`impl gpui_kit::Global for AppTheme {}` | 无。 |
  | `contrast.rs` | `ContrastFailure` | 派生 `Clone, Debug, PartialEq`（`PaletteError` 派生 `Debug` 需要它）。字段照规格。 |
  | `registry.rs` | `PaletteFormat`、`PaletteError` | 照规格，`#[error]` 文本逐字一致。`ThemeRegistry` 由 T8 定义，T1 不写，避免私有字段未读警告。 |
  | `kit.rs` | `pub fn apply_to_kit(theme: &AppTheme, kit: &mut gpui_kit::component::Theme)` | 见下。 |

  ```rust
  pub struct RadiusTokens { pub xs: Pixels, pub sm: Pixels, pub md: Pixels, pub lg: Pixels, pub full: Pixels, pub panel: Pixels }
  pub struct BorderTokens { pub width: Pixels, pub divider_width: Pixels, pub control_width: Pixels, pub panel_outline: Pixels }
  pub struct SpaceTokens { pub panel_gap: Pixels, pub panel_inset: Pixels, pub panel_padding: Pixels, pub section_gap: Pixels, pub control_height: Pixels, pub control_padding_x: Pixels, pub control_gap: Pixels, pub node_padding: Pixels, pub row_height: Pixels }
  pub struct FontTokens { pub size_sm: Pixels, pub size_md: Pixels, pub size_lg: Pixels }
  pub struct ElevationTokens { pub panel_blur: Pixels, pub panel_y: Pixels, pub panel_spread: Pixels, pub popover_blur: Pixels, pub popover_y: Pixels, pub popover_spread: Pixels, pub node_blur: Pixels, pub node_y: Pixels, pub control_blur: Pixels, pub control_y: Pixels }
  pub struct HighlightTokens { pub offset_y: Pixels }
  pub struct MaterialTokens { pub backdrop_blur: Pixels }
  pub struct CanvasStyleTokens { pub grid_size: Pixels, pub grid_dot: Pixels, pub edge_width: Pixels, pub edge_active_width: Pixels }
  ```

  字段与 [规格 › 数值对照](../modules/theme.md#数值对照) 的 `Rust 字段` 列一一对应，顺序同表。

  `apply_to_kit` 只做规格列出的九项赋值，不改 Kit 的其他字段：`kit.mode` ← `ResolvedMode::Light` 映射 `ThemeMode::Light`、`Dark` 映射 `ThemeMode::Dark`（穷尽 `match`）；`kit.background` ← `colors.surface.canvas`；`kit.popover` ← `colors.surface.panel`；`kit.foreground` ← `colors.text.primary`；`kit.muted` ← `colors.surface.sunken`；`kit.border` ← `colors.border.default`；`kit.primary` ← `colors.accent.default`；`kit.danger` ← `colors.status.danger`；`kit.radius` ← `style.radius.md`。颜色字段在 `ThemeColor` 上，经 `Theme` 的 `DerefMut` 直接写 `kit.background = ...`。`ThemeMode` 从 `gpui_kit::component::ThemeMode` 导入。

- **步骤**
  1. 同步 `rust` 分支最新的 `Cargo.lock`。
  2. 在根 `Cargo.toml` 追加依赖块。
  3. 创建 `library/theme/Cargo.toml`、`src/theme.rs`、`src/contracts.rs`。
  4. 按上表创建七个模块文件的定义和空的 `color.rs`。
  5. 运行 `cargo build -p theme`，生成锁文件变更；再运行 `cargo test -p theme --no-run`，让开发依赖（`test-support` 特性、`insta`）进入锁文件。
  6. 检查 `git diff Cargo.lock`：只新增 `gpui-kit` 系列、`toml` 系列及其传递依赖，没有升级任何已有包。
  7. 运行完成条件中的依赖图检查。
- **注意事项**
  - 不要运行 `cargo update`。若构建试图升级已有包，用 `cargo update -p <包> --precise <锁文件原版本>` 恢复。
  - `gpui-kit` 依赖 `gpui-pre =0.3.15`（在 Kit 内以 `gpui` 为名）。crates.io 已有 `gpui-pre 0.3.16`，但 Kit 锁定 `=0.3.15`；不要单独添加 `gpui-pre` 或 `gpui`，否则会出现两份 GPUI。
  - 关闭 Kit 默认特性后不含 `assets`（图标与字体资源）和 `web-threads`。本包与示例都不需要它们；`ui` 需要时在自己的清单里加特性，不改根清单。
  - 现有业务 crate 在各自清单里直接写 `serde` 等版本，本任务不改它们；工作区依赖只供 `library/` 包使用。
  - 首次构建会编译整套 GPUI，耗时较长。Linux 需要 X11、Wayland、xkbcommon、fontconfig 等系统开发库；macOS 不需要 Xcode 的 Metal 编译器（Kit 启用 `runtime_shaders`）。
  - `ThemePreference` 不在 T1 定义：它的 serde 适配器在 T2，类型由 T6 写入 `appearance.rs`。
  - 日志：无，本任务只声明类型，`apply_to_kit` 是无失败路径的同步赋值。i18n：`PaletteError` 的各变体由 `ui` 本地化，键见 [§7 UI 本地化交接](#ui-本地化交接)；本包不放文案。
- **测试**　无新增测试。
- **完成条件**
  - `cargo build -p theme --locked` 退出 0，无警告。
  - `cargo metadata --locked --format-version 1 --no-deps` 退出 0（确认根清单仍合法、锁文件与清单一致）。
  - `cargo metadata --locked --format-version 1 | jq -r '[.packages[] | select(.name == "gpui-pre")] | map(.version) | join(",")'` 输出恰为 `0.3.15`。
  - `cargo tree -d --workspace -e normal,dev | grep -E '^gpui'` 无输出（没有重复的 GPUI 系列包）。
  - `cargo metadata --locked --format-version 1 --no-deps | jq -r '.packages[] | select(.name == "theme") | .dependencies[] | select(.path != null) | .name'` 无输出。

### T2 颜色运算

- **目的**　集中实现十六进制、对比度、混色与明度调整，使对比度检查、强调色覆盖、外部调色板解析与偏好序列化使用同一套规则；分散实现会让同一颜色在不同路径得出不同结论。
- **前置**　T1 的空 `color.rs` 与 `ResolvedMode`。
- **文件**　修改 `library/theme/src/color.rs`（整体写入）。
- **接口**（全部为 crate 内项）

  | 项 | 签名 | 行为 |
  |---|---|---|
  | 解析 | `pub(crate) fn parse_hex_color(text: &str) -> Option<Rgba>` | 只接受 `#` 加 6 或 8 位 ASCII 十六进制数字（大小写均可），不修剪空白。6 位时 alpha 为 1。其他一律 `None`。 |
  | 格式化 | `pub(crate) fn format_hex_rgb(color: Rgba) -> String` | 输出小写 `#rrggbb`，各通道 `(c * 255.0).round()` 后夹到 0–255，丢弃 alpha。 |
  | 对比度 | `pub(crate) fn contrast_ratio(foreground: Hsla, background: Hsla) -> f32` | WCAG 2.x：通道按 0.04045 阈值线性化，相对亮度 `0.2126 R + 0.7152 G + 0.0722 B`，比值 `(L1 + 0.05) / (L2 + 0.05)`，L1 取较大者。前景 alpha 小于 1 时先按 alpha 合成到背景上。背景 alpha 小于 1 时，分别把背景合成到纯白和纯黑上计算，取两者较小值。 |
  | 混色 | `pub(crate) fn mix_srgb(color: Rgba, other: Rgba, weight: f32) -> Rgba` | 在 sRGB 编码值上逐通道 `color * weight + other * (1 - weight)`，alpha 为 1。等价于 CSS `color-mix(in srgb, color weight, other)`。 |
  | 明度调整 | `pub(crate) fn raise_contrast(color: Hsla, backgrounds: &[Hsla], minimum: f32, mode: ResolvedMode) -> Hsla` | 若 `color` 对每个背景的 `contrast_ratio` 都不低于 `minimum`，原样返回。否则 `Light` 时 HSL 明度每步减 0.01、`Dark` 时每步加 0.01（夹在 0–1），每步重算，最多 100 步，首次全部达标即返回；100 步后返回最后一步的颜色（此时明度已到 0 或 1）。色相、饱和度、alpha 不变。 |
  | serde 适配器 | `pub(crate) mod accent_hex`，内含 `pub(crate) fn serialize<S: Serializer>(value: &Option<Rgba>, serializer: S) -> Result<S::Ok, S::Error>` 与 `pub(crate) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Rgba>, D::Error>` | 供 `#[serde(with = "crate::color::accent_hex")]` 使用。`Some` 写 `format_hex_rgb` 的字符串，`None` 写 `null`。读取 `null` 得 `None`；读取字符串时只接受恰为 7 个字符的 `#rrggbb`（经 `parse_hex_color`），否则返回 `D::Error::custom("expected #rrggbb")`。 |
  | 测试辅助 | `#[cfg(test)] pub(crate) fn hex_string(color: Hsla) -> String` | 把颜色转为 `Rgba` 后按四舍五入输出小写 `#rrggbb`，alpha 舍入后不等于 255 时输出 `#rrggbbaa`。供本文件与 T7 的测试与快照使用。 |

- **步骤**
  1. 写 `parse_hex_color` 与 `format_hex_rgb`。
  2. 写相对亮度、合成和 `contrast_ratio`。
  3. 写 `mix_srgb` 与 `raise_contrast`。
  4. 写 `accent_hex` 模块与 `hex_string`。
  5. 写下方单元测试。
- **注意事项**
  - GPUI 的 `Rgba` 自带 serde，写出 `#rrggbbaa` 且接受 `#rgb`；`Rgba::try_from(&str)` 还会修剪空白。两者都不满足契约（偏好写 `#rrggbb`，外部调色板只接受 `#rrggbb` 与 `#rrggbbaa`），所以一律用本文件的函数，不要用 GPUI 的解析或 serde。
  - `impl Debug for Rgba` 与 `From<Rgba> for u32` 用截断（`as u32`）而不是四舍五入，经 `Hsla` 往返后会差 1；格式化与测试比较只用本文件的函数。
  - `Hsla` 与 `Rgba` 互转用 GPUI 的 `From` 实现；`Hsla::alpha(a)` 返回替换 alpha 后的新值。
  - `parse_hex_color` 的通道值按 `byte as f32 / 255.0` 计算，与 `gpui_kit::rgba` 相同，使外部调色板与内置调色板的同一十六进制值得到相等的 `Hsla`（T8 的测试依赖这一点）。
  - 混色按 sRGB 编码值进行，不先线性化，与 `master:apps/web/src/lib/appearance.ts` 中 `registerAppearance` 的 `color-mix(in srgb, ...)` 一致。
  - 日志：无，纯函数，调用方处理结果。i18n：无，`accent_hex` 的错误只在反序列化失败时返回给 `ui`，`ui` 按偏好读取失败处理，不显示该文本。
- **测试**（`color.rs` 末尾 `#[cfg(test)] mod tests`）

  | 测试名 | 断言 |
  |---|---|
  | `hex_parser_accepts_only_six_or_eight_digits` | 接受 `#409eff`、`#409EFF`、`#00000080`；拒绝 `409eff`、`#fff`、`#ffff`、` #409eff`、`#409eff `、`#40 9eff`、`#gggggg`、`#409eff0`、空串。 |
  | `hex_format_rounds_channels` | `format_hex_rgb(parse_hex_color("#409eff"))` 为 `#409eff`；0 到 255 每个灰度值 `v`，经 `Rgba → Hsla → Rgba` 后格式化仍为 `#vvvvvv`。 |
  | `contrast_matches_wcag_reference` | 白对黑为 21.0（误差 0.01）；`#1A1A1A` 对 `#FFFFFF` 为 17.40（误差 0.01，规格 Graphite Light 的值）；`#00000080` 对 `#FFFFFF` 与 `#808080` 对 `#FFFFFF` 相差不超过 0.05。 |
  | `translucent_background_uses_worse_case` | 前景 `#000000`、背景 `#FFFFFF80` 的结果等于前景 `#000000` 对“`#FFFFFF80` 合成到纯黑”的比值。 |
  | `srgb_mix_matches_color_mix` | `#409eff` 与黑按 0.8 混合为 `#337ecc`，与白按 0.8 混合为 `#66b1ff`。 |
  | `raise_contrast_moves_lightness_until_minimum` | `#ffff00` 以 `Light` 对 `#FFFFFF`、`#F3F3F3` 调整后两者比值都不低于 4.5，且明度低于原色；`#000080` 以 `Dark` 对 `#161616` 调整后不低于 4.5；已达标的 `#1A1A1A` 对 `#FFFFFF` 原样返回。 |
  | `accent_hex_serde_writes_rrggbb` | 测试内定义带 `#[serde(with = "super::accent_hex", default)]` 字段的结构：`Some(#409eff)` 序列化为 `"#409eff"`，`None` 为 `null`；读取 `"#409EFF"` 得 `Some`，读取 `"#409eff80"`、`"#fff"`、`"409eff"` 失败，读取 `null` 得 `None`。 |

- **完成条件**　`cargo test -p theme --lib color::tests` 报告 7 passed、0 failed；`cargo build -p theme` 退出 0（允许 §3 所述的 `dead_code` 警告）。

### T3 风格令牌

- **目的**　给出两套视觉风格的全部数值，使控件和自绘画布只按令牌取值；数值错一处，Figma 与界面就会不一致。
- **前置**　T1 的 `StyleTheme`、`StyleTokens` 与八个子结构。
- **文件**　修改 `library/theme/src/style.rs`（在 T1 定义之后追加）；创建 `library/theme/tests/style.rs`；由 `insta` 生成 `library/theme/tests/snapshots/style__style_tokens_match_spec_tables.snap`。
- **接口**
  - `static PRECISION: StyleTokens` 与 `static TACTILE: StyleTokens`（模块私有），取值逐字段照 [规格 › 数值对照](../modules/theme.md#数值对照) 的 Precision、Tactile 列，单位为像素，用 `gpui_kit::px`（`const fn`）。`default_size`：Precision 为 `Size::Small`，Tactile 为 `Size::Medium`（`gpui_kit::component::Size`），对应 [规格 › 尺寸档](../modules/theme.md#尺寸档) 的默认档 `sm`、`md`。
  - `impl StyleTokens { pub fn for_style(style: StyleTheme) -> &'static StyleTokens }`：穷尽 `match`，`Precision` 返回 `&PRECISION`，`Tactile` 返回 `&TACTILE`。调用方：T7、T8、`ui`、node-graph、rich-text。

  ```rust
  impl StyleTokens {
      pub fn for_style(style: StyleTheme) -> &'static StyleTokens {
          match style {
              StyleTheme::Precision => &PRECISION,
              StyleTheme::Tactile => &TACTILE,
          }
      }
  }
  ```

- **步骤**
  1. 在 `style.rs` 写两个静态值和 `for_style`。
  2. 创建 `tests/style.rs`，写下方测试。
  3. 运行测试生成快照，逐行对照规格数值表审阅，再提交快照。
- **注意事项**
  - 负值照表写（如 `popover_spread` 为 `px(-4.)`、`px(-8.)`）。`radius.full` 为 999，不要用 Kit 的 `9999`。
  - 尺寸档表（按钮高、输入框高等）由 Kit 的 `Size` 决定，本包不复制这些数值；`space.control_height`、`space.row_height` 等于默认档高度（24、32）。
  - 静态值不能用 `LazyLock` 以外的运行时初始化；`px` 与结构字面量都是常量表达式，直接写 `static`。
  - 日志：无，静态数据。i18n：风格显示名由 `ui` 本地化，键见 [§7](#ui-本地化交接)；本包不放名称。
- **测试**（`tests/style.rs`，只用 `theme::` 公共路径）

  | 测试名 | 断言 |
  |---|---|
  | `style_tokens_match_spec_tables` | `insta::assert_snapshot!` 快照 `format!("Precision\n{:#?}\nTactile\n{:#?}", ...)`。审阅时与规格数值表逐项一致。 |
  | `default_size_matches_control_height` | Precision：`default_size == Size::Small`，`space.control_height == space.row_height == px(24.)`；Tactile：`Size::Medium`、`px(32.)`。 |

- **完成条件**　`cargo test -p theme --test style` 报告 2 passed、0 failed，快照已审阅并提交；`cargo build -p theme` 退出 0。

### T4 内置调色板

- **目的**　录入 Graphite、Paper、Tide 的 Light 与 Dark 语义色，并固定令牌名与字段的一一对应，使外部调色板解析、对比度检查和测试都按同一张名表工作。
- **前置**　T1 的颜色结构与 `ColorPalette`、`PaletteId`。
- **文件**　修改 `library/theme/src/palette.rs`（在 T1 定义之后追加）；由 `insta` 生成 `library/theme/src/snapshots/` 下 `builtin_palette_values` 的快照（文件名以 `insta` 输出为准，形如 `theme__palette__tests__builtin_palette_values.snap`）。
- **接口**（全部为 crate 内项）

  | 项 | 签名 | 行为 |
  |---|---|---|
  | 令牌顺序 | `pub(crate) const COLOR_TOKEN_NAMES: [&str; 30]` | 按规格语义色表的行序：`surface/canvas`、`surface/panel`、`surface/sunken`、`surface/raised`、`surface/node`、`surface/scrim`、`text/primary`、`text/secondary`、`text/muted`、`text/on_accent`、`border/default`、`border/subtle`、`border/focus`、`accent/default`、`accent/hover`、`accent/subtle`、`accent/text`、`state/hover`、`state/pressed`、`state/selected`、`status/success`、`status/warning`、`status/danger`、`status/info`、`canvas/grid`、`canvas/edge`、`canvas/edge_active`、`canvas/port`、`effect/shadow`、`effect/highlight`。 |
  | 由数组构造 | `pub(crate) fn from_values(values: [Hsla; 30]) -> ColorTokens`（`impl ColorTokens`） | `values[i]` 写入 `COLOR_TOKEN_NAMES[i]` 对应的字段。用数组解构 `let [canvas, panel, ...] = values;` 取值，不用下标。 |
  | 按名取值 | `pub(crate) fn token(&self, name: &str) -> Option<Hsla>`（`impl ColorTokens`） | 名字在表中时返回对应字段，否则 `None`。用穷尽的字符串 `match`。 |
  | 内置 id | `pub(crate) const BUILTIN_PALETTE_IDS: [&str; 3]` | `graphite`、`paper`、`tide`。 |
  | 内置调色板 | `pub(crate) fn builtin_palettes() -> [ColorPalette; 3]` | 顺序同 `BUILTIN_PALETTE_IDS`，`name` 为 `Graphite`、`Paper`、`Tide`。 |
  | Graphite | `pub(crate) fn graphite() -> ColorPalette` | 供 T8 在查找失败时兜底，与 `builtin_palettes()[0]` 相同。 |

- **步骤**
  1. 写 `COLOR_TOKEN_NAMES`、`from_values`、`token`。
  2. 为六个调色板模式各写一个模块私有 `const [u32; 30]`，元素为 `0xRRGGBBAA`，取自 [规格 › 语义色](../modules/theme.md#语义色) 三张表，按令牌顺序排列。
  3. 写把 `[u32; 30]` 经 `gpui_kit::rgba(value).into()` 转成 `[Hsla; 30]` 再调用 `from_values` 的私有函数，以及 `graphite()` 与 `builtin_palettes()`。
  4. 写下方单元测试，运行生成快照，逐行对照规格三张表审阅后提交。
- **注意事项**
  - 规格中不透明色写作 6 位（如 `#F3F3F3`），录入时必须补 `FF`（`0xF3F3F3FF`）；只有带 8 位的值（如 `#00000052`）原样录入。`gpui_kit::rgba` 读 `0xRRGGBBAA`，`gpui_kit::rgb` 读 `0xRRGGBB`，只用 `rgba`。
  - 内置调色板不经过外部解析器，避免运行时解析失败需要 `unwrap`。
  - 日志：无，静态数据。i18n：内置调色板的显示名由 `ui` 本地化（键见 [§7](#ui-本地化交接)）；`name` 字段只作外部调色板的显示名来源。
- **测试**（`palette.rs` 末尾 `#[cfg(test)] mod tests`）

  | 测试名 | 断言 |
  |---|---|
  | `token_names_map_to_distinct_fields` | 名表 30 项且互不相同；构造 30 个互不相同的颜色传入 `from_values`，`token(COLOR_TOKEN_NAMES[i])` 依次等于第 `i` 个颜色；`token("surface/unknown")` 为 `None`。 |
  | `builtin_palettes_define_every_token` | 三个调色板的 id、`name` 与顺序如上；六个模式的每个令牌名 `token` 均为 `Some`，令牌数都是 30。 |
  | `dark_surfaces_are_never_pure_black` | 三个 Dark 模式中除 `surface/scrim` 外的 `surface/*` 都不是 `#000000`；`surface/canvas` 分别为 `#161616`、`#1B1815`、`#0E1320`。 |
  | `builtin_palette_values` | 测试内写一个四舍五入的十六进制格式化闭包，生成 `<id> <light|dark> <令牌名> <hex>` 的 180 行文本，`insta::assert_snapshot!`。 |

- **完成条件**　`cargo test -p theme --lib palette::tests` 报告 4 passed、0 failed，快照已审阅并提交；`cargo build -p theme` 退出 0（允许 §3 所述的 `dead_code` 警告）。

### T5 对比度检查

- **目的**　把规格的对比度规则表变成一个函数，内置调色板测试、强调色覆盖测试和外部调色板拒绝都调用它，保证三处结论一致。
- **前置**　T1 的 `ContrastFailure`、`ResolvedMode`；T2 的 `contrast_ratio`；T4 的 `ColorTokens::token` 与内置调色板（测试用）。
- **文件**　修改 `library/theme/src/contrast.rs`（在 T1 定义之后追加）。
- **接口**（crate 内项）

  ```rust
  pub(crate) struct ContrastRule {
      pub(crate) foregrounds: &'static [&'static str],
      pub(crate) backgrounds: &'static [&'static str],
      pub(crate) minimum: f32,
  }

  pub(crate) const CONTRAST_RULES: [ContrastRule; 5];

  pub(crate) fn contrast_failures(tokens: &ColorTokens, mode: ResolvedMode) -> Vec<ContrastFailure>;
  ```

  `CONTRAST_RULES` 按规格表的五行顺序：① 前景 `text/primary`、`text/secondary`、`text/muted`、`accent/text`、`status/success`、`status/warning`、`status/danger`、`status/info`，背景 `surface/panel`、`surface/canvas`、`surface/node`、`surface/raised`、`surface/sunken`，最低 4.5；② `text/on_accent` 对 `accent/default`、`accent/hover`，4.5；③ `canvas/edge`、`canvas/edge_active` 对 `surface/canvas`，3；④ `canvas/port` 对 `surface/node`，3；⑤ `border/focus` 对 `surface/panel`、`surface/sunken`，3。

  `contrast_failures` 按规则顺序、前景顺序、背景顺序遍历，`ratio < minimum` 时追加 `ContrastFailure { mode, foreground, background, ratio, minimum }`，`foreground`、`background` 取规则表中的 `&'static str`。名字查不到颜色时跳过该对（只在名表与规则表不一致时发生，由测试保证不会发生）。调用方：T7 测试、T8 的 `load_palette`。

- **步骤**
  1. 写 `ContrastRule`、`CONTRAST_RULES`、`contrast_failures`。
  2. 写下方单元测试。
- **注意事项**
  - 透明前景的合成与半透明背景的处理都在 T2 的 `contrast_ratio` 内完成，这里不再合成。
  - 比较用 `ratio < minimum`，不加容差；内置调色板的最小余量是 Tide Light `canvas/edge` 的 3.01。
  - 日志：无。外部调色板的拒绝日志由 T8 记录一次。i18n：无，`ContrastFailure` 的展示由 `ui` 按 `theme.palette_error.contrast_item` 键完成（见 [§7](#ui-本地化交接)）。
- **测试**（`contrast.rs` 末尾 `#[cfg(test)] mod tests`）

  | 测试名 | 断言 |
  |---|---|
  | `rule_names_exist_in_token_table` | 规则表中的每个名字都在 `COLOR_TOKEN_NAMES` 中。 |
  | `builtin_palettes_pass_contrast_rules` | 三个调色板的 Light 与 Dark 调用 `contrast_failures` 都返回空。 |
  | `builtin_key_ratios_match_spec` | [规格 › 对比度](../modules/theme.md#对比度) 表的 24 个值逐一相等（保留两位小数后比较）：`text/primary` 对 `surface/panel`；`text/muted` 对五个表面的最小值；`text/on_accent` 对 `accent/default`；`canvas/edge` 对 `surface/canvas`。 |
  | `failures_list_every_failing_pair` | 取 Graphite Light，把 `text.muted` 改为 `#FFFFFF`：结果恰有 5 项，前景都是 `text/muted`，背景依次为规则①的五个表面，`minimum` 都是 4.5，`mode` 为 `Light`。另把 `text.primary` 改为 `#1A1A1A40`（25% 不透明）后结果包含前景 `text/primary` 的失败项。 |

- **完成条件**　`cargo test -p theme --lib contrast::tests` 报告 4 passed、0 failed；`cargo build -p theme` 退出 0（允许 §3 所述的 `dead_code` 警告）。

### T6 明暗模式与偏好

- **目的**　提供 `AppearanceMode::resolve` 与可序列化的 `ThemePreference`，让 `ui` 能保存偏好、读取旧版本写出的偏好，并在系统外观未知时得到与旧版一致的 `Dark`。
- **前置**　T1 的 `AppearanceMode`、`ResolvedMode`、`StyleTheme`、`PaletteId`；T2 的 `accent_hex`。
- **文件**　修改 `library/theme/src/appearance.rs`（在 T1 定义之后追加）；创建 `library/theme/tests/preference.rs`；由 `insta` 生成 `library/theme/tests/snapshots/preference__preference_defaults_match_legacy.snap`。
- **接口**

  ```rust
  impl AppearanceMode {
      pub fn resolve(self, system: Option<ResolvedMode>) -> ResolvedMode;
  }

  #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
  #[serde(default)]
  #[non_exhaustive]
  pub struct ThemePreference {
      pub style: StyleTheme,
      pub palette: PaletteId,
      pub appearance: AppearanceMode,
      #[serde(with = "crate::color::accent_hex")]
      pub accent_override: Option<Rgba>,
  }
  ```

  `resolve`：`Light` 返回 `Light`，`Dark` 返回 `Dark`，`System` 返回 `system`，`system` 为 `None` 时返回 `Dark`。调用方：T8、`ui`。

  `ThemePreference` 相对规格只补 `Default` 派生：`#[serde(default)]` 需要它，各字段缺省即规格的“`Precision`、`graphite`、`Dark`、无覆盖”。字段名即 JSON 键（`style`、`palette`、`appearance`、`accent_override`），枚举值为 `snake_case` 字符串，`PaletteId` 为字符串。未知字段忽略（不加 `deny_unknown_fields`）。`Rgba` 从 `gpui_kit::Rgba` 导入。

- **步骤**
  1. 用 `git show master:apps/web/src/stores/settings.ts` 阅读 `defaultUiSettings` 与 `uiSettings`（约第 49–58 行），用 `git show master:apps/web/src/lib/appearance.ts` 阅读 `registerAppearance`，确认旧缺省为 `dark`、`system` 跟随系统外观。旧键 `ui.theme`、`ui.primaryColor` 的读取与非法值回落由 `ui` 实现，本包只保证缺省值一致。
  2. 在 `appearance.rs` 写 `AppearanceMode::resolve` 与 `ThemePreference`。
  3. 创建 `tests/preference.rs`，写下方测试，运行生成快照并审阅。
- **注意事项**
  - `#[non_exhaustive]` 使其他 crate 不能用结构字面量构造 `ThemePreference`；测试与 `ui` 用 `ThemePreference::default()` 再给字段赋值。
  - `accent_override` 的非法字符串使整个 `ThemePreference` 反序列化失败，这是 serde 的默认行为；是否改为回落 `None` 见 [§8 第 12 项](#8-待定问题)。
  - `ResolvedMode` 不带 serde，它不持久化。
  - 日志：无，纯函数与 serde；反序列化失败由 `ui` 处理并记录。i18n：风格、调色板、明暗模式的显示名由 `ui` 本地化，键见 [§7](#ui-本地化交接)。
- **测试**（`tests/preference.rs`）

  | 测试名 | 断言 |
  |---|---|
  | `appearance_resolves_system_and_fixed_modes` | `System` + `Some(Light)` → `Light`；`System` + `Some(Dark)` → `Dark`；`System` + `None` → `Dark`；`Light` + `Some(Dark)` → `Light`；`Dark` + `Some(Light)` → `Dark`。 |
  | `preference_defaults_match_legacy` | `ThemePreference::default()` 为 `Precision`、`graphite`、`Dark`、`None`；`serde_json::to_string_pretty` 的结果做 `insta::assert_snapshot!`，快照为四个键且 `accent_override` 为 `null`。 |
  | `preference_reads_empty_partial_and_unknown_fields` | `{}` 读得缺省值；`{"appearance":"light"}` 只改变 `appearance`；`{"style":"tactile","palette":"tide","future_key":{"nested":1}}` 读得 `Tactile`、`tide`，其余缺省。 |
  | `accent_override_round_trips_as_rrggbb` | `{"accent_override":"#409EFF"}` 读得 `Some`，再序列化得 `"accent_override": "#409eff"`；`"#409eff80"` 与 `"#fff"` 读取失败；`null` 读得 `None`。 |
  | `resolved_mode_displays_lowercase` | `ResolvedMode::Light.to_string()` 为 `light`，`Dark` 为 `dark`。 |

- **完成条件**　`cargo test -p theme --test preference` 报告 5 passed、0 failed，快照已审阅并提交；`cargo build -p theme` 退出 0。

### T7 主题合成

- **目的**　由风格、调色板、模式和可选强调色合成不可变的 `AppTheme`，并给出各层级投影与顶部内高光；这是 `ui` 和控件包读取外观的唯一入口。
- **前置**　T2 的 `mix_srgb`、`raise_contrast`、`contrast_ratio`、`hex_string`；T3 的 `for_style`；T4 的内置调色板；T5 的 `contrast_failures`（测试用）。
- **文件**　修改 `library/theme/src/app_theme.rs`（在 T1 定义之后追加）；由 `insta` 生成 `library/theme/src/snapshots/` 下 `shadows_follow_style_and_palette` 与 `override_contrast_report` 两个快照。
- **接口**

  ```rust
  impl AppTheme {
      pub fn resolve(style: &StyleTokens, palette: &ColorPalette, mode: ResolvedMode, accent_override: Option<Rgba>) -> AppTheme;
      pub fn shadow(&self, elevation: Elevation) -> Vec<BoxShadow>;
      pub fn top_highlight(&self) -> Option<BoxShadow>;
  }
  ```

  `resolve`：
  1. `colors` 取 `palette.light` 或 `palette.dark` 的克隆，`style` 取 `style` 的克隆，`palette` 字段取 `palette.id` 的克隆，`mode` 取参数。
  2. `style_theme`：`*style == *StyleTokens::for_style(StyleTheme::Tactile)` 时为 `Tactile`，否则为 `Precision`（理由见 [§8 第 3 项](#8-待定问题)）。
  3. `accent_override` 为 `Some(c)` 时，先把 `c` 的 alpha 设为 1，再按 [规格 › 强调色覆盖](../modules/theme.md#强调色覆盖) 改写：`accent.default`、`border.focus`、`canvas.edge_active` 为 `c`；`accent.hover` 为 `mix_srgb(c, 黑, 0.8)`（Light）或 `mix_srgb(c, 白, 0.8)`（Dark）；`accent.subtle` 为 `c` 的 alpha 0.10（Light）或 0.16（Dark）；`state.selected` 为 `c` 配上调色板原 `state.selected` 的 alpha；`accent.text` 为 `raise_contrast(c, 五个表面, 4.5, mode)`，五个表面为 `surface.panel`、`surface.canvas`、`surface.node`、`surface.raised`、`surface.sunken`；`text.on_accent` 在白色与 `surface.canvas` 中取对 `c` 的 `contrast_ratio` 较高者，相等取白色。
  4. 发出日志后返回。

  `shadow`：从 `style.elevation` 取该层级的模糊、纵向偏移与扩散（`Node`、`Control` 没有扩散令牌，扩散为 0），横向偏移恒为 0，颜色为 `colors.effect.shadow`，`inset` 为 `false`。模糊、偏移、扩散全为 0 时不加这一项。随后若 `top_highlight()` 为 `Some`，追加它。返回顺序：外投影在前，内高光在后。

  `top_highlight`：`style.highlight.offset_y` 为 0 时返回 `None`；否则返回 `BoxShadow { color: colors.effect.highlight, offset: point(px(0.), offset_y), blur_radius: px(0.), spread_radius: px(0.), inset: true }`。

  调用方：T8、T9、T10、`ui`、node-graph（`Elevation::Node`）。

- **步骤**
  1. 用 `git show master:apps/web/src/lib/appearance.ts` 阅读 `registerAppearance` 中 `--el-color-primary-dark-2` 的 `color-mix(in srgb, primary 80%, #000 或 #fff)`，确认悬停色的混合方向：亮色混黑、暗色混白。保留该混合；丢弃 Element Plus 的 `light-1…9` 色阶与宿主消息。
  2. 写 `resolve`（不含覆盖）、`shadow`、`top_highlight`。
  3. 写强调色覆盖。
  4. 写日志与下方单元测试，运行生成快照并审阅。
- **注意事项**
  - `BoxShadow`、`point`、`px`、`Rgba`、`Hsla` 从 `gpui_kit` 导入。`BoxShadow` 字段都是公开的，直接写结构字面量。
  - `resolve` 不分配大对象：只克隆两个令牌结构和 id 字符串；`raise_contrast` 最多 100 步。规格要求单次不超过 50µs。
  - 规格命名表中“`popover` 另加背景模糊”不是 `BoxShadow`，`shadow` 不返回它；浮层的背景模糊由调用方读取 `style.material.backdrop_blur`，GPU 不支持时按规格退回不透明表面。
  - 覆盖后的结果不保证满足对比度规则表的全部行（例如 `#409eff` 在 Light 下 `text/on_accent` 只有 2.78），这是规格内的冲突，见 [§8 第 1 项](#8-待定问题)。测试只断言算法保证的部分，并用快照记录现状。
  - `state.selected` 跟随覆盖色时保留调色板原 alpha，是对规格“同样跟随覆盖色”的实施解释，见 [§8 第 2 项](#8-待定问题)。
  - 日志：在 `resolve` 末尾发 `tracing::debug!(style = ?style_theme, palette = %palette.id.0, mode = %mode, accent_override = accent_override.is_some(), "theme resolved")`。不开 span：解析是同步短操作，沿用调用方的 span。不记录颜色值。i18n：无，本任务没有用户可见文本。
- **测试**（`app_theme.rs` 末尾 `#[cfg(test)] mod tests`，用 `crate::palette::builtin_palettes()` 与 `crate::color::hex_string`）

  | 测试名 | 断言 |
  |---|---|
  | `resolve_copies_tokens_without_override` | Graphite、Dark、Precision、无覆盖：`colors == palette.dark`，`style == *for_style(Precision)`，`style_theme`、`palette`、`mode` 正确。 |
  | `resolve_detects_style_theme` | 传入 `for_style(Tactile)` 得 `Tactile`；传入其克隆仍得 `Tactile`；传入 `for_style(Precision)` 得 `Precision`。 |
  | `accent_override_derives_family` | 覆盖 `#409eff`，Graphite Light：`accent.default`、`border.focus`、`canvas.edge_active` 为 `#409eff`，`accent.hover` 为 `#337ecc`，`accent.subtle` 为 `#409eff1a`，`state.selected` 为 `#409eff1f`，`text.on_accent` 为 `#ffffff`。Graphite Dark：`accent.hover` 为 `#66b1ff`，`accent.subtle` 为 `#409eff29`，`state.selected` 为 `#409eff33`，`text.on_accent` 为 `#161616`。 |
  | `accent_text_meets_contrast_on_every_surface` | 覆盖色 `#409eff`、`#ffff00`、`#000080` × 三个调色板 × 两种模式：`accent.text` 对五个表面的 `contrast_ratio` 都不低于 4.5。 |
  | `override_contrast_report` | 同上 18 种组合，把 `contrast_failures` 的结果按 `<覆盖色> <调色板> <模式> <前景> <背景> <比值保留两位>` 逐行输出并 `insta::assert_snapshot!`。快照记录现状，供 §8 第 1 项决策，不作通过标准。 |
  | `shadows_follow_style_and_palette` | Graphite Dark 下两种风格 × 四个层级的 `shadow` 与 `top_highlight` 逐项格式化（颜色用 `hex_string`，几何用像素值）后快照；另断言 Precision 的 `Panel`、`Node`、`Control` 为空，`Popover` 恰 1 项（偏移 4、模糊 16、扩散 -4），Tactile 四个层级都是 2 项且第 2 项 `inset` 为真。 |
  | `top_highlight_absent_when_offset_zero` | Precision 为 `None`；Tactile 为 `Some`，`inset` 为真、纵向偏移 1、颜色等于 `colors.effect.highlight`。 |
  | `resolve_stays_within_budget` | `#[ignore = "timing check, run with --release"]`。带覆盖色 `#ffff00` 的 Graphite Light 连续解析 10 000 次，平均耗时低于 50µs。 |

- **完成条件**　`cargo test -p theme --lib app_theme::tests` 报告 7 passed、1 ignored、0 failed，快照已审阅并提交；`cargo test -p theme --release --lib app_theme::tests::resolve_stays_within_budget -- --ignored` 报告 1 passed；`cargo build -p theme` 退出 0。

### T8 注册表与外部调色板

- **目的**　持有内置与外部调色板，按契约加载并拒绝不可读的外部调色板，把偏好解析为 `AppTheme` 且从不失败；这是 `ui` 唯一需要调用的解析入口。
- **前置**　T4 的名表、内置调色板与 `graphite()`；T5 的 `contrast_failures`；T6 的 `ThemePreference` 与 `AppearanceMode::resolve`；T7 的 `AppTheme::resolve`；T2 的 `parse_hex_color`。
- **文件**　修改 `library/theme/src/registry.rs`（在 T1 定义之后追加）；创建 `library/theme/tests/registry.rs`、`library/theme/tests/fixtures/palette.json`、`library/theme/tests/fixtures/palette.toml`。
- **接口**

  ```rust
  pub struct ThemeRegistry { palettes: Vec<ColorPalette> }

  impl ThemeRegistry {
      pub fn with_builtins() -> ThemeRegistry;
      pub fn load_palette(&mut self, source: &str, format: PaletteFormat) -> Result<PaletteId, PaletteError>;
      pub fn palette(&self, id: &PaletteId) -> Option<&ColorPalette>;
      pub fn palettes(&self) -> impl Iterator<Item = &ColorPalette>;
      pub fn resolve(&self, preference: &ThemePreference, system: Option<ResolvedMode>) -> AppTheme;
  }
  ```

  | 方法 | 行为 |
  |---|---|
  | `with_builtins` | `palettes` 为 `builtin_palettes()` 的三项，顺序 graphite、paper、tide。 |
  | `load_palette` | 按下列顺序检查，首个失败即返回：① `source.len() > 65_536` → `TooLarge`；② 按 `format` 用 `serde_json::from_str` 或 `toml::from_str` 读成私有结构 `PaletteSource`，失败 → `Parse`；③ `id` 等于 `BUILTIN_PALETTE_IDS` 之一 → `ReservedId`；④ 依次对 `Light`、`Dark`，按令牌顺序检查每个令牌名：表中没有 → `MissingToken { mode, token }`，值不是字符串或 `parse_hex_color` 返回 `None` → `InvalidColor { mode, token }`；⑤ 对两种模式调用 `contrast_failures` 并按 Light、Dark 顺序拼接，非空 → `Contrast { failures }`。全部通过后构造 `ColorPalette`：已有同 id 的外部调色板时原位替换，否则追加到末尾；返回 `PaletteId`。失败时注册表不变。 |
  | `palette` | 按 id 查找。 |
  | `palettes` | `self.palettes.iter()`：内置在前，外部按首次加载顺序。 |
  | `resolve` | `mode = preference.appearance.resolve(system)`；调色板按 `preference.palette` 查找，查不到时记 `warn` 并改用 `graphite`；`AppTheme::resolve(StyleTokens::for_style(preference.style), palette, mode, preference.accent_override)`。 |

  私有解析结构（未知顶层字段被忽略；`light`、`dark` 中的未知键与任意类型的值被忽略）：

  ```rust
  #[derive(Deserialize)]
  struct PaletteSource {
      id: String,
      name: String,
      light: BTreeMap<String, TokenValue>,
      dark: BTreeMap<String, TokenValue>,
  }

  #[derive(Deserialize)]
  #[serde(untagged)]
  enum TokenValue {
      Text(String),
      Other(IgnoredAny),
  }
  ```

  另加一个 crate 内方法 `fn reason(&self) -> &'static str`（`impl PaletteError`），穷尽 `match` 返回 `too_large`、`parse`、`missing_token`、`invalid_color`、`reserved_id`、`contrast`，只用于日志字段。

- **步骤**
  1. 在 `registry.rs` 写 `ThemeRegistry`、`with_builtins`、`palette`、`palettes`。
  2. 写 `PaletteSource`、`TokenValue` 与 `load_palette` 的五步检查和插入。
  3. 写 `resolve` 与 `reason`。
  4. 加入下方日志。
  5. 手写两个夹具：`palette.json` 用 Graphite 的 60 个值，`id` 为 `graphite-copy`、`name` 为 `Graphite Copy`，顶层另加 `"format_version": 2` 与 `"author": {"handle": "sample"}`，`light` 中另加 `"surface/glass": "#FFFFFF"` 与 `"future/weight": 3`；`palette.toml` 用 Tide 的 60 个值，`id` 为 `tide-copy`、`name` 为 `Tide Copy`，顶层另加 `format_version = 2`，`[dark]` 中另加 `"surface/glass" = "#000000"`。
  6. 创建 `tests/registry.rs`，写下方测试。
- **注意事项**
  - 大小判断在解析之前，用字节长度 `source.len()`，上限 64 KiB 即 65 536 字节，等于上限可以加载。
  - TOML 中带 `/` 的键必须加引号：`"surface/canvas" = "#F3F3F3"`。
  - `id`、`name`、`light`、`dark` 缺任一项或类型不对都归 `Parse`；`light` 或 `dark` 中缺令牌归 `MissingToken`，不以缺省值补齐。
  - `MissingToken`、`InvalidColor` 的 `token` 与 `ContrastFailure` 的名字都取 `COLOR_TOKEN_NAMES` 或规则表中的 `&'static str`，不要从输入借用。
  - `resolve` 的兜底不得 `unwrap`：先查 `PaletteId::default()`，再查不到（只在注册表被破坏时发生）就用 `graphite()` 新建一份，放在局部变量中借用。
  - `ThemeRegistry` 照契约不加派生；规格要求它 `Send + Sync`，`Vec<ColorPalette>` 自然满足。
  - 外部调色板是新格式，`master` 没有对应文件；两个夹具按本任务步骤 5 手写，不含任何用户数据。
  - 日志（直接用 `tracing`，不开 span，沿用 `ui` 的调用 span）：
    - `load_palette` 失败时在返回前记录一次 `tracing::warn!(palette_id = %id, reason = error.reason(), failures, "palette rejected")`。`id` 在第 ② 步成功后才有值，`TooLarge`、`Parse` 时用不带 `palette_id` 字段的另一条 `warn!`；`failures` 为 `Contrast` 的失败项数，其他变体为 0。不记录来源字符串、颜色值或文件路径。`ui` 收到错误后只做本地化展示，不再以 `warn` 及以上重复记录。
    - `load_palette` 成功时 `tracing::debug!(palette_id = %id, replaced, "palette loaded")`，`replaced` 表示是否替换了同 id 的外部调色板。
    - `resolve` 回落时 `tracing::warn!(palette_id = %preference.palette.0, fallback = "graphite", "palette not registered")`。
  - i18n：`PaletteError` 六个变体由 `ui` 映射为 `theme.palette_error.*` 键，`Contrast` 的每个 `ContrastFailure` 用 `theme.palette_error.contrast_item` 展示，见 [§7](#ui-本地化交接)。
- **测试**（`tests/registry.rs`；夹具用 `include_str!("fixtures/palette.json")` 读取，变体在测试内先 `serde_json::from_str::<serde_json::Value>` 再修改后序列化，或对 TOML 文本做字符串替换）

  | 测试名 | 断言 |
  |---|---|
  | `builtins_are_listed_in_order` | `palettes()` 的 id 依次为 graphite、paper、tide，`palette(&PaletteId("paper".into()))` 为 `Some`。 |
  | `valid_json_and_toml_palettes_load` | 两个夹具分别以 `Json`、`Toml` 加载成功，返回 `graphite-copy`、`tide-copy`，`palettes()` 共 5 项，`name` 为夹具值，`graphite-copy` 的 `light` 等于内置 Graphite 的 `light`。 |
  | `unknown_fields_are_ignored` | 夹具中的未知顶层字段、未知令牌键和非字符串的未知值不影响加载（由上一测试的夹具覆盖，本测试另在 JSON 的 `dark` 中加入 `"future/list": [1, 2]` 后仍加载成功）。 |
  | `oversized_source_is_rejected` | JSON 夹具末尾补空格到 65 537 字节 → `TooLarge`；补到恰好 65 536 字节 → 加载成功。 |
  | `malformed_source_is_rejected` | `"{"` 以 `Json` → `Parse`；`"id ="` 以 `Toml` → `Parse`；删除 `name` 的 JSON → `Parse`。 |
  | `missing_token_names_mode_and_token` | 从 `dark` 删除 `text/muted` → `MissingToken { mode: Dark, token: "text/muted" }`。 |
  | `invalid_color_names_mode_and_token` | `light` 的 `accent/default` 改为 `"#fff"` → `InvalidColor { mode: Light, token: "accent/default" }`；改为数字 `12` → 同一变体。 |
  | `builtin_ids_are_reserved` | `id` 改为 `paper` → `ReservedId`，`palettes()` 仍为 3 项。 |
  | `low_contrast_palette_is_rejected` | `dark` 的 `text/muted` 改为 `#333333` → `Contrast`，`failures` 非空且每项 `mode` 为 `Dark`、`foreground` 为 `text/muted`；`palette` 查不到该 id。 |
  | `later_external_palette_replaces_earlier` | 先后加载同 id、不同 `name` 的两份 JSON：`palettes()` 为 4 项，第 4 项 `name` 为后者。 |
  | `resolve_falls_back_to_graphite` | 偏好的调色板为 `missing`：结果 `palette` 为 `graphite`，`colors` 等于 Graphite Dark。 |
  | `resolve_uses_preference_and_system_mode` | 偏好 `Tactile`、`tide`、`System`：`system` 为 `Some(Light)` 时 `mode` 为 `Light`、`style_theme` 为 `Tactile`、`palette` 为 `tide`；`system` 为 `None` 时 `mode` 为 `Dark`。 |
  | `public_types_are_send_sync` | 测试内 `fn assert_send_sync<T: Send + Sync + 'static>() {}` 对 `AppTheme`、`ColorPalette`、`ThemeRegistry`、`ThemePreference`、`StyleTokens`、`PaletteError` 调用。 |

  `PaletteError` 是 `#[non_exhaustive]`，测试用 `assert!(matches!(result, Err(PaletteError::MissingToken { mode: ResolvedMode::Dark, token: "text/muted" })))` 这类写法。

- **完成条件**　`cargo test -p theme --test registry` 报告 13 passed、0 failed；`cargo build -p theme` 退出 0 且无警告。

### T9 Kit 投影测试与调用顺序

- **目的**　证明 `apply_to_kit` 后 Kit 组件与 Base 层（滚动条、拖拽手柄）读到的颜色与 `AppTheme` 一致，并固定 `ui` 必须遵守的两步调用顺序；顺序错了，切换明暗时 Kit 会用自带配色覆盖本包的颜色。
- **前置**　T1 的 `apply_to_kit`；T4 的内置调色板；T7 的 `AppTheme::resolve`。
- **文件**　修改 `library/theme/src/kit.rs`（在 `apply_to_kit` 之后追加 `#[cfg(test)] mod tests`）。
- **接口**　无新增公共项。规定调用顺序（写入 `ui` 施工单，并由 T10 示范）：

  1. `cx.set_global(app_theme.clone())`；
  2. `gpui_kit::component::Theme::change(kit_mode, None, cx)`，`kit_mode` 由 `app_theme.mode` 映射；
  3. `gpui_kit::component::Theme::update(cx, |kit| apply_to_kit(&app_theme, kit))`。

  第 2 步之前须已调用过一次 `gpui_kit::init(cx)`。

- **步骤**
  1. 阅读 `gpui-component-0.12.0/src/theme/mod.rs` 中 `Theme::update`、`Theme::edit`、`Theme::change`、`Theme::sync_base` 的源码说明（Kit 源码可在 `~/.cargo/registry/src/*/gpui-component-0.12.0/` 找到）。
  2. 在 `kit.rs` 写下方测试。
- **注意事项**
  - 规格写的是在一次 `Theme::update` 中调用 `apply_to_kit`。但 `Theme::edit` 在闭包返回后若发现 `mode` 变了，会重新加载该模式已注册的 Kit 配置，覆盖闭包写入的颜色。所以模式可能变化时必须先 `Theme::change` 再 `Theme::update`；模式不变时第 2 步是重载同一模式，结果不受影响。规格未写这一顺序，见 [§8 第 4 项](#8-待定问题)。
  - 投影目标是 `gpui_kit::component::Theme`。`gpui_kit::base::Theme` 不直接写：`Theme::update` 结束时调用 `sync_base`，按 Kit 主题重建 Base 层副本。不要用 `Theme::global_mut` 绕过 `update`，那样 Base 层与 `tokens` 不会同步。
  - `gpui_kit::component::Theme` 含 `Rc`，不是 `Send`；它只在 UI 线程使用，`AppTheme` 不持有它。
  - 测试使用 `#[gpui_kit::test]` 与 `gpui_kit::TestAppContext`。开启 `test-support` 后 `gpui_kit::*` 会导出 GPUI 的 `test` 宏并遮蔽 Rust 的 `#[test]`，所以测试模块只按名字导入所需类型，不写 `use gpui_kit::*`。若宏展开报找不到 `gpui`，在测试模块内加 `extern crate gpui_kit as gpui;`（Kit 的 `lib.rs` 说明了这一别名用法）。
  - 测试在 `cx.update(|cx| { ... })` 中先调用 `gpui_kit::init(cx)`。
  - 日志：无，`apply_to_kit` 是同步赋值，没有失败路径。i18n：无。
- **测试**（`kit.rs` 的 `#[cfg(test)] mod tests`）

  | 测试名 | 断言 |
  |---|---|
  | `kit_fields_follow_app_theme` | 对 Graphite Light Precision 与 Tide Dark Tactile 两个主题，按三步顺序应用后：`Theme::global(cx)` 的 `mode`、`background`、`popover`、`foreground`、`muted`、`border`、`primary`、`danger`、`radius` 与映射来源相等；`gpui_kit::base::Theme::global(cx)` 的 `appearance` 与模式一致，`tokens.colors.primary` 等于 `accent.default`，`tokens.radius.md` 等于 `style.radius.md`。 |
  | `kit_projection_survives_mode_switch` | 先应用 Graphite Light，再按三步顺序应用 Graphite Dark：Kit 的 `background` 等于 Graphite Dark 的 `surface.canvas`，`mode` 为 `ThemeMode::Dark`。 |

- **完成条件**　`cargo test -p theme --lib kit::tests` 报告 2 passed、0 failed；`cargo build -p theme` 退出 0。

### T10 示例窗口

- **目的**　提供不依赖 `ui` 的人工检查入口，让设计与开发在同一窗口里看两套风格、三套调色板、明暗与跟随系统的全部组合，并示范 `ui` 挂载主题的正确顺序。
- **前置**　T8 的 `ThemeRegistry`；T9 规定的调用顺序；T7 的 `shadow`、`top_highlight`。
- **文件**　创建 `library/theme/examples/gallery.rs`。cargo 自动发现示例，不修改 `Cargo.toml`。
- **接口**　无公共项。运行命令 `cargo run -p theme --example gallery`。示例只使用 `theme` 与 `gpui_kit` 的公共接口（示例是独立 crate，看不到 `pub(crate)` 项）。
- **步骤**
  1. `main` 中调用 `gpui_kit::application().run(|cx| { ... })`，先 `gpui_kit::init(cx)`，再 `gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| cx.new(|cx| Gallery::new(window, cx)))`；`open_window` 返回 `Result`，失败时调用 `cx.quit()` 退出，不 `unwrap`，不打印。
  2. `Gallery` 持有 `ThemeRegistry::with_builtins()`、一个 `ThemePreference`、系统外观 `Option<ResolvedMode>` 和外观订阅 `Subscription`。`new` 中用 `window.appearance()` 映射得到系统外观（`Light`、`VibrantLight` → `Light`；`Dark`、`VibrantDark` → `Dark`，穷尽 `match`），用 `cx.observe_window_appearance(window, ...)` 在系统外观变化时更新并重新应用，然后首次应用主题。
  3. 写 `apply(&mut self, cx)`：`registry.resolve(&preference, system)`，按 T9 的三步顺序挂载，`cx.notify()`。
  4. 顶部工具条放三组 Kit `Button`：风格（Precision、Tactile）、调色板（遍历 `registry.palettes()` 的 id）、外观（System、Light、Dark），以及一个切换强调色覆盖（无、`#409eff`）的按钮。按钮尺寸用 `Sizable::with_size(theme.style.default_size)`。点击修改 `preference` 后调用 `apply`。
  5. 主体按风格令牌排版：外层 `gap(style.space.panel_gap)`、`p(style.space.panel_inset)`；左侧面板 `bg(surface.panel)`、圆角 `radius.panel`、边框宽 `border.panel_outline`、颜色 `border.default`、`shadow(Elevation::Panel)`，内容为 `text.primary`、`text.secondary`、`text.muted`、`accent.text` 的示例文字（字号 `font.size_md`、`font.size_sm`）和四种 `status/*` 色块；右侧为画布区，`bg(surface.canvas)`，用 GPUI `canvas` 元素按 `style.canvas.grid_size` 间距绘制点阵（颜色 `canvas.grid`），上面放两个节点卡片（`surface.node`、`border.default`、`radius.md`、`space.node_padding`、`shadow(Elevation::Node)`）和一个浮层卡片（`surface.raised`、`radius.lg`、`shadow(Elevation::Popover)`）。
  6. 底部放 30 个令牌色块，标注令牌名，字段逐个列出（示例看不到 `COLOR_TOKEN_NAMES`）。
  7. 运行完成条件中的构建命令，并在本机人工检查下列组合。
- **注意事项**
  - 先读 `.agents/skills/gpui-kit` 与 `.agents/skills/gpui-kit-design-guides`，在固定版本源码中核对 `Button`、`Sizable`、`canvas`、`paint_quad`、`fill`、边框与圆角方法的精确签名；不要按 React 或旧版 GPUI 的写法类推。
  - 示例里所有颜色、圆角、间距、投影都取令牌，不写颜色字面量。点阵的点径取 `style.canvas.grid_dot`；示例只画点阵、不画连线。
  - 点阵每帧按可见区域计算点位，点数随窗口面积增长；不要缓存成图片。
  - 跟随系统的平台差异：macOS 由系统外观通知触发 `observe_window_appearance`；Windows 与 Linux 依赖 GPUI 提供的窗口外观，Linux 上取决于桌面环境是否通过门户报告外观。GPUI 0.3.15 的 `Window::appearance` 总是返回一个值，示例始终传 `Some`；`None`（按 `Dark` 解析）只在调用方拿不到窗口外观时出现，见 [§8 第 13 项](#8-待定问题)。
  - 示例不调用 `ThemeRegistry::load_palette`，不读文件。
  - 日志：无，示例不安装 `tracing` 订阅者，库事件不输出。i18n：无，示例不随应用发行，按钮与标注为开发者自用英文。
- **测试**　无自动测试。人工检查清单（在 macOS 上全部执行，Windows、Linux 可用时执行并记录平台）：

  | 检查 | 预期 |
  |---|---|
  | 2 风格 × 3 调色板 × Light/Dark 共 12 组 | 每组切换后整窗颜色、圆角、间距一起变化，Kit 按钮与自绘区域颜色一致。 |
  | Precision | 面板贴边、无面板投影、无顶部内高光；只有浮层有投影；控件高 24。 |
  | Tactile | 面板间距 8、四周 1px 描边、柔和投影与顶部内高光；控件高 32。 |
  | System | 在系统设置切换明暗，窗口随之切换且无需重启。 |
  | 明暗切换后 | Kit 按钮的主色与背景不回到 Kit 自带配色（验证 T9 的顺序）。 |
  | 强调色覆盖 `#409eff` | 主按钮、焦点相关色与 `accent.text` 跟随变化。 |

- **完成条件**　`cargo build -p theme --example gallery` 退出 0 且无警告；`cargo clippy -p theme --all-targets -- --deny warnings` 退出 0；人工检查清单逐项记录结果（含未检查的平台及原因）。

## 7. 最终验收

T10 合并后，由模块负责人在仓库根执行：

```sh
cargo build -p theme --locked
cargo test -p theme --locked
cargo clippy -p theme --locked --all-targets -- --deny warnings
cargo fmt --check
cargo build -p theme --locked --example gallery
cargo metadata --locked --format-version 1 --no-deps | jq -r '.packages[] | select(.name == "theme") | .dependencies[] | select(.path != null) | .name'
cargo metadata --locked --format-version 1 | jq -r '[.packages[] | select(.name == "gpui-pre" or .name == "gpui-kit")] | map(.name + " " + .version) | sort | join(",")'
cargo tree -d --workspace -e normal,dev | grep -E '^gpui'
```

预期：

- 前五条退出 0，无警告。
- `cargo test -p theme --locked` 报告单元测试 24 passed、1 ignored（T2 7、T4 4、T5 4、T7 7+1、T9 2），集成测试 20 passed（`style` 2、`preference` 5、`registry` 13），0 failed。
- 第六条无输出：`theme` 没有路径依赖，不依赖 `crates/` 下任何包、`types` 或其他 `library/` 包。
- 第七条输出恰为 `gpui-kit 0.12.0,gpui-pre 0.3.15`。
- 第八条无输出（`grep` 退出码 1）：工作区只解析到一份 GPUI。
- 计时：`cargo test -p theme --release --lib app_theme::tests::resolve_stays_within_budget -- --ignored` 报告 1 passed。

完成清单（来自 [`../AGENTS.md`](../AGENTS.md#完成条件独立交付)）：

| 条件 | 证据 |
|---|---|
| 契约与代码一致 | 逐项对照 [规格 › 契约](../modules/theme.md#契约contracts) 与 `src/contracts.rs` 的再导出：类型名、字段、派生、签名一致；相对规格的补充只有 T1、T6 表中列出的派生与 `Display`。 |
| fmt、Clippy、测试通过 | 上方命令。 |
| 令牌完整性 | T4 `token_names_map_to_distinct_fields`、`builtin_palettes_define_every_token`；T3 `style_tokens_match_spec_tables`。 |
| 对比度 | T5 `builtin_palettes_pass_contrast_rules`、`builtin_key_ratios_match_spec`；外部调色板 T8 `low_contrast_palette_is_rejected`。 |
| 暗色无纯黑 | T4 `dark_surfaces_are_never_pure_black`。 |
| 强调色覆盖 | T7 `accent_override_derives_family`、`accent_text_meets_contrast_on_every_surface`；规格要求的“派生结果满足全表”未达成，现状见 `override_contrast_report` 快照与 [§8 第 1 项](#8-待定问题)。 |
| 偏好兼容 | T6 `preference_reads_empty_partial_and_unknown_fields`、`accent_override_round_trips_as_rrggbb`；未知调色板回落 T8 `resolve_falls_back_to_graphite`。 |
| 外部调色板 | T8 的 `oversized_source_is_rejected`、`malformed_source_is_rejected`、`missing_token_names_mode_and_token`、`invalid_color_names_mode_and_token`、`builtin_ids_are_reserved`、`low_contrast_palette_is_rejected`、`unknown_fields_are_ignored`。 |
| Kit 桥接 | T9 `kit_fields_follow_app_theme`、`kit_projection_survives_mode_switch`。 |
| 设计稿对齐 | 未覆盖：仓库内没有导出的 Figma 变量清单，见 [§8 第 9 项](#8-待定问题)。 |
| 旧设置映射 | 属于 `ui` 验收；本包以 T6 `preference_defaults_match_legacy` 保证缺省值与旧版一致。 |
| 依赖边 | 上方 `cargo metadata` 两条检查。 |
| 失败、取消与进度路径 | 外部调色板六种失败（T8）、偏好读取失败（T2、T6）、调色板回落（T8）。所有操作同步且短，没有取消与进度。 |
| 性能 | T7 `resolve_stays_within_budget`（release）。 |
| 线程 | T8 `public_types_are_send_sync`。 |

### UI 本地化交接

本包不产生文案。以下键交给 `ui` 施工单登记（`en` 与 `zh-CN`），旧版词典见 `master:packages/i18n/src/locales/{en,zhCn}.json`。`ui` 把 `PaletteError` 的每个变体映射到对应键；`{mode}` 用明暗显示名键的文本填充。

| 键 | en | zh-CN | 旧键 |
|---|---|---|---|
| `settings.theme.appearance` | Appearance mode | 外观模式 | `外观模式` |
| `settings.theme.appearance.system` | Follow system | 跟随系统 | `跟随系统` |
| `settings.theme.appearance.light` | Light | 浅色 | `浅色` |
| `settings.theme.appearance.dark` | Dark | 深色 | `深色` |
| `settings.theme.accent` | Theme color | 主题颜色 | `主题颜色` |
| `settings.theme.style` | Visual style | 视觉风格 | 无 |
| `settings.theme.style.precision` | Precision | 精密扁平 | 无 |
| `settings.theme.style.tactile` | Tactile | 轻触觉悬浮 | 无 |
| `settings.theme.palette` | Color palette | 调色板 | 无 |
| `settings.theme.palette.graphite` | Graphite | 石墨 | 无 |
| `settings.theme.palette.paper` | Paper | 纸感 | 无 |
| `settings.theme.palette.tide` | Tide | 潮汐 | 无 |
| `theme.palette_error.too_large` | The palette file is larger than 64 KiB. | 调色板文件超过 64 KiB。 | 无 |
| `theme.palette_error.parse` | The palette file cannot be read. | 无法读取调色板文件。 | 无 |
| `theme.palette_error.missing_token` | The {mode} palette is missing {token}. | {mode}调色板缺少 {token}。 | 无 |
| `theme.palette_error.invalid_color` | The {mode} color {token} must be #rrggbb or #rrggbbaa. | {mode}颜色 {token} 必须是 #rrggbb 或 #rrggbbaa。 | 无 |
| `theme.palette_error.reserved_id` | This palette ID is reserved for a built-in palette. | 该调色板 ID 已被内置调色板占用。 | 无 |
| `theme.palette_error.contrast` | The palette fails {count} contrast checks. | 调色板有 {count} 项对比度检查未通过。 | 无 |
| `theme.palette_error.contrast_item` | {mode}: {foreground} on {background} is {ratio}, needs {minimum}. | {mode}：{foreground} 在 {background} 上为 {ratio}，至少需要 {minimum}。 | 无 |

## 8. 待定问题

1. **强调色覆盖与对比度验收冲突。** 规格的派生算法令 `border/focus`、`canvas/edge_active` 等于覆盖色，`text/on_accent` 只在白色与 `surface/canvas` 中选择，无法满足规格“任取 `#409eff`、`#ffff00`、`#000080`，派生结果满足上表”。按规格算法计算：`#409eff` 在三套 Light 下 `text/on_accent` 对 `accent/default` 为 2.78、`border/focus` 对 `surface/panel` 为 2.62–2.78、`canvas/edge_active` 对 `surface/canvas` 为 2.40–2.51；`#ffff00` 在三套 Light 下同类比值约 1.0–1.7；`#000080` 在三套 Dark 下 `border/focus` 与 `canvas/edge_active` 约 1.0–1.2。需要决定：放宽验收，或修改派生（例如焦点色与选中连线也做明度调整、`text/on_accent` 增加黑色候选）。T7 按规格算法实现，只测算法保证的部分，并用 `override_contrast_report` 快照记录现状。
2. **覆盖时 `state/selected` 的透明度。** 规格只说“同样跟随覆盖色”。T7 保留调色板原 `state/selected` 的 alpha，只替换颜色；需规格确认。
3. **`AppTheme::resolve` 没有 `StyleTheme` 参数。** 契约的 `resolve(style: &StyleTokens, ...)` 无法得知 `AppTheme::style_theme` 应填哪一种风格。T7 用值比较判定：等于 Tactile 的令牌即 `Tactile`，否则 `Precision`，为此给样式结构加了 `PartialEq` 派生。建议契约改为接收 `StyleTheme`，或从 `StyleTokens` 中取得风格。
4. **Kit 主题的调用顺序。** 规格写在单次 `Theme::update` 中调用 `apply_to_kit`，但 Kit 在 `mode` 变化时会在闭包后重载自带配置并覆盖颜色。T9 规定先 `Theme::change` 再 `Theme::update`。建议把该顺序写入规格的“对其他模块的要求”，或在契约中增加一个封装两步的函数。
5. **Kit 其余字段映射（规格原有待定问题）。** T1 只映射规格给出的九项。Kit 0.12 的 `ThemeColor` 还有：`primary_foreground`、`primary_hover`、`primary_active`、`popover_foreground`、`muted_foreground`、`accent`、`accent_foreground`、`secondary` 系列、`ring`、`selection`、`input`、`caret`、`link` 系列、`list` 系列、`table` 系列、`tab` 系列、`sidebar` 系列、`scrollbar` 系列、`success`/`warning`/`info` 系列、`button_*` 系列、`title_bar`、`status_bar`、`overlay`、`drag_border`、`window_border`，`Theme` 上还有 `radius_lg`、`shadow`、`focus_ring`、`font_size`。在规格补齐映射前，这些字段保持 Kit 自带值，Kit 组件的悬停、前景与焦点环可能与本包配色不一致（T10 人工检查可见）。
6. **规则值没有令牌。** 控件状态与规则对照中的焦点环 2px 偏移 1px 与 3px 偏移 2px、禁用不透明度 0.45、按压位移 0.5px、浮层不透明度 0.92 都没有 `StyleTokens` 字段。`ui` 需要焦点环与禁用值。需决定是否作为新令牌加入契约（令牌只增不删）。
7. **公共数据类型规则与契约不一致。** `crates/AGENTS.md` 要求带 `pub` 字段的公共结构体加 `#[non_exhaustive]` 并实现 `Default`；契约中的 `ColorPalette`、`ColorTokens`、`StyleTokens` 及其子结构没有这两项。T1 按契约实现；加上 `#[non_exhaustive]` 会使控件包无法用结构字面量构造假值，需规格权衡。
8. **规格关于 `Rgba` serde 的描述。** 规格称 `Hsla` 与 `Rgba` 不带 serde 实现；GPUI 0.3.15 的两者实际都带 serde（写出 `#rrggbbaa`，接受 `#rgb`）。本包仍按契约用自己的适配器写 `#rrggbb`，规格措辞需更正。
9. **设计稿对齐测试缺少输入。** 规格要求 CI 比较“仓库内导出的变量清单”，仓库中目前没有该文件，也没有约定其格式与导出者。在该文件存在前，本施工单不实现设计稿对齐测试。
10. **半透明背景的对比度。** 规格只规定透明前景先合成。外部调色板的 `surface/*` 或 `accent/default` 可能带透明度；T2 对半透明背景取“合成到纯白”和“合成到纯黑”两者中较低的比值。需决定保留该算法，还是要求这些令牌不透明并在加载时拒绝。
11. **外部调色板 `id` 的取值。** 规格只禁止与内置重名，未限制空字符串、长度或字符集。T8 接受任意字符串。
12. **`accent_override` 的非法值。** 按 serde 默认行为，非法字符串使整份 `ThemePreference` 读取失败。旧版对非法 `primaryColor` 回落缺省色；是否改为回落 `None` 需决定（旧键的回落由 `ui` 完成，不受影响）。
13. **`System` 的“取不到”从何而来。** GPUI 0.3.15 的 `App::window_appearance` 与 `Window::appearance` 都返回非可选的 `WindowAppearance`，无法区分“系统没有报告”。`ui` 何时传 `None` 需在 `ui` 施工单中确定。
14. **`accent/text` 的调整范围。** 规格只要求 `accent/text` 对 `surface/panel` 达到 4.5；为满足对比度规则表第①行，T7 对 `surface/panel`、`surface/canvas`、`surface/node`、`surface/raised`、`surface/sunken` 五个表面同时调整。需规格确认。

规格原有的“外部调色板的位置与发现”和“字号与 `fontScale`”两项不影响本包实现，仍在 [规格 › 待定问题](../modules/theme.md#待定问题) 中跟踪。
