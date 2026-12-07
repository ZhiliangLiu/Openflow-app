# rich-text 任务拆解

## 1. 概览

`rich-text` 是自研的 GPUI 富文本编辑器控件，`ui` 的文档视图和画布文本节点共用它编辑 Markdown 与旧版混合 HTML。控件只接收已解码的原文，按顶层块记录源范围：未改动的块原样写回，改动过的块重新序列化；它还处理中文输入法、跨块选择、局部撤销、任务列表、查找替换和复杂表格。行为、契约与验收以 [rich-text 规格](../modules/rich-text.md) 为准，持久化与编码边界见 [text](../modules/text.md)，宿主职责见 [ui](../modules/ui.md)，颜色令牌见 [theme](../modules/theme.md)。

本文术语：

| 术语 | 含义 |
|---|---|
| 块 | `SourceDocument` 的一个顶层单元，对应 Markdown 解析树根节点的一个直接子节点 |
| 块前间隔（gap） | 上一个块结束到本块开始之间的原文字节，通常是空行；首块的间隔即文档前导文本 |
| 原始块 | 有源范围且当前内容等于打开时内容（baseline）的块，序列化时直接取原文切片 |
| 原样块 | `BlockContent::Opaque`：编辑器不编辑、只原样保留并只读显示的块（前置元数据、链接定义、原始 HTML 等） |
| 叶子 | 一段可放置光标的行内文本（段落、标题、代码块正文、列表项段落、表格单元格段落）；图片在叶子文本里占一个 `U+FFFC` |
| 叶子键 | `leaf_key(block, leaf)` 得到的 `u64`，交给 GPUI Kit `editor_host` 换取几何信息 |
| 事务 | `Transaction`：把文档中一段连续的块整体替换为另一组块，带前后选区，可逆 |
| 组合 | 输入法预编辑（marked text）。组合期间只改显示，不改文档 |

## 2. 实施者规则

- 只修改当前任务“文件”字段列出的路径。代码中不写任何注释（含 `///`、`//!`）；`#[expect(..., reason = "...")]` 等属性不算注释。测试之外不用 `unwrap`、`expect`、`panic!`、`unreachable!`、`todo!`、`unimplemented!`，不写 `unsafe`，不用 `let _ =` 丢弃可失败调用的结果。
- 不新增依赖。只使用任务 1 写入 `library/rich-text/Cargo.toml` 的依赖；任务 1 之外的任何任务都不改 `library/rich-text/Cargo.toml` 与 `Cargo.lock`；根 `Cargo.toml` 只由 theme 施工单 T1 修改。
- GPUI 只经 `gpui-kit` 取得：`use gpui_kit::{...}` 即 GPUI 类型，组件在 `gpui_kit::component`，基础层在 `gpui_kit::base`。不要直接依赖或引用 `gpui`、`gpui-pre` 包名。
- `library/` 包不依赖 `crates/` 下任何 crate，也不依赖 `types`、`logging`。日志直接用 `tracing` 宏，带结构化字段，默认 target 不覆盖。禁止在任何级别记录原文、叶子文本、搜索词、链接地址、图片地址或图片数据；只记录 ID、计数、字节数、耗时和固定类别字符串。逐键、逐帧、逐次组合的事件最多 `trace`。
- 控件不产生任何界面文案。需要展示给用户的错误由 `ui` 按 `EditError` 变体取本地化文案（键见任务 1）。无障碍标签可以保留英文。
- 迁移行为前先用 `git -C <主检出路径> show master:<路径>` 阅读各任务列出的 `master` 符号；不要把 TypeScript 粘贴进 Rust。
- 每个任务结束时 `cargo build -p rich-text` 必须成功。任务 1 至 11 之间，尚未接线的内部函数和枚举变体会产生 `dead_code` 警告（例如任务 10 之前的 `parse_fragment`、任务 11 之前的表格操作），这是允许的中间状态；任务 8、10、11 全部合入后，除第 7 节列出的两处 `expect` 外不得再有任何警告。任何时候都不得用 `allow` 抑制警告。
- 用每个任务“完成条件”中的命令验证，并如实报告结果与跳过项。

## 3. 依赖图与并行

### 3.1 前置（跨施工单）

- **theme 施工单任务 1（脚手架）**：已合入。它在根 `Cargo.toml` 的 `[workspace.dependencies]` 中提供 `gpui-kit = { version = "=0.12.0", default-features = false, features = ["gpui-pre", "component", "x11"] }`、`theme = { path = "library/theme" }`、`rich-text = { path = "library/rich-text" }`、`tracing`，以及 `markdown`、`html5ever`、`markup5ever_rcdom`、`unicode-segmentation` 四个解析依赖，并创建可构建的 `library/theme`。本施工单任务 1 依赖它。
- **theme 施工单中提供正文、选区令牌的任务**：已合入。即 [theme 施工单](theme.md) 的 T3 风格令牌、T4 内置调色板、T7 主题合成与 T8 注册表。它们提供 `theme::{AppTheme, ResolvedMode, ThemeRegistry, ThemePreference}`，其中 `AppTheme { mode, style, colors }` 实现 `gpui_kit::Global`，含 `colors.text.*`、`colors.accent.text`、`colors.accent.subtle`、`colors.state.selected`、`colors.surface.sunken`、`colors.border.default` 与 `style.font.size_md`（`Pixels`），`ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)` 返回 `AppTheme`。本施工单任务 7 起依赖它；任务 2 至 6、9 不依赖 theme，可与 theme 施工单并行。

### 3.2 依赖图

任务 1 → 任务 2；任务 2 → {任务 3, 任务 4, 任务 5}；{任务 3, 任务 5} → 任务 6；{任务 5, 任务 6} → 任务 9；{任务 6, theme 令牌任务} → 任务 7；任务 7 → {任务 8, 任务 10}；{任务 4, 任务 7} → 任务 11；{任务 8, 任务 9, 任务 10, 任务 11} → 任务 12。

建议顺序与理由：先做不依赖 GPUI 的部分（块模型、写回、旧 HTML、编辑操作、会话与撤销、查找），它们风险最低、可用纯单元测试验证，并能与 theme 施工单同时推进；GPUI 视图建立在稳定的会话接口之上；输入法、交互和复杂表格各占独立文件，可在视图之后并行；复杂表格依规格待定问题的结论排在最后，完成前打开含旧 HTML 表格的文档返回 `UnsupportedStructure`，由宿主沿用原文编辑器。“编辑操作”“会话与撤销”“查找替换引擎”“旧版混合 HTML”各为独立任务，使它们按文件归属并行，且都在 GPUI 之前完成测试。

### 3.3 并行分组

| 波次 | 同波并行任务 | 需要已完成 |
|---|---|---|
| 1 | 任务 1 脚手架、契约与共享内部类型 | theme 施工单任务 1 |
| 2 | 任务 2 块文档模型与源范围 | 任务 1 |
| 3 | 任务 3 Markdown 写回；任务 4 旧版混合 HTML；任务 5 编辑操作 | 任务 2 |
| 4 | 任务 6 编辑会话 | 任务 3、5 |
| 5 | 任务 7 GPUI 编辑视图；任务 9 查找替换引擎 | 任务 7 需要 6 与 theme T3、T4、T7、T8；任务 9 需要 5、6 |
| 6 | 任务 8 输入法；任务 10 链接、图片、任务列表与粘贴；任务 11 复杂表格 | 任务 7（任务 11 另需任务 4） |
| 7 | 任务 12 示例、人工验收与最终验收 | 任务 8 至 11 |

### 3.4 文件归属

任务 1 预先创建全部模块文件，并写入所有跨文件共享的类型和函数签名（函数体为桩）。之后每个文件只由下表的“实现任务”修改，同一文件的先后修改者总在不同波次，不会同时编辑。

| 路径 | 创建 | 实现任务（按顺序） |
|---|---|---|
| `Cargo.lock` | 已存在 | 任务 1 |
| `library/rich-text/Cargo.toml`、`src/rich_text.rs`、`src/contracts.rs` | 已存在 | 任务 1 |
| `src/document.rs`、`src/parse.rs` | 任务 1 | 任务 2 |
| `src/markdown_writer.rs` | 任务 1 | 任务 3 |
| `src/html.rs` | 任务 1 | 任务 4 |
| `src/editing.rs` | 任务 1 | 任务 5 |
| `src/session.rs` | 任务 1 | 任务 6 |
| `src/search.rs` | 任务 1 | 任务 9 |
| `src/editor.rs` | 任务 1（桩） | 任务 7，然后任务 10 |
| `src/input.rs` | 任务 1（空实现） | 任务 8 |
| `src/table.rs`、`src/table_view.rs` | 任务 1 | 任务 11 |
| `tests/fixtures/readme-mixed-html.md`、`docs-readme.md`、`task-list-and-table.md`、`complex-html-table.md` | 任务 2 | 任务 2 |
| `tests/fixtures/legacy-tiptap-marks.md` | 任务 4 | 任务 4 |
| `tests/editor.rs` | 任务 7 | 任务 7 |
| `tests/ime.rs` | 任务 8 | 任务 8 |
| `tests/interaction.rs` | 任务 10 | 任务 10 |
| `tests/table.rs` | 任务 11 | 任务 11 |
| `examples/editor.rs`、`examples/large_document.rs` | 任务 12 | 任务 12 |

`Cargo.lock` 串行规则：任务 1 在 theme 任务 1 合入后执行，并与 `node-graph` 及其他模块中更新 `Cargo.lock` 的步骤串行。后提交的一方先合入已提交的锁文件，再运行 `cargo build -p rich-text` 解析本包依赖；不运行不带 `--precise` 的 `cargo update`。

跨模块：本包没有需要别的模块实现的 Rust 端口。宿主集成（保存、原文模式切换、链接打开、图片授权）由 `ui` 依据本包契约实现并在 `ui` 验收；本包测试只用测试窗口和事件接收器。

合并：每个子 agent 只提交其任务“文件”字段内的路径；任务 12 的执行者运行第 7 节最终验收并汇总结果。

## 4. 最终文件树

| 文件 | 负责内容 |
|---|---|
| `library/rich-text/Cargo.toml` | 包清单与依赖 |
| `library/rich-text/src/rich_text.rs` | 模块声明与 `contracts` 的根再导出 |
| `library/rich-text/src/contracts.rs` | 公共契约：`EditorEvent`、`EditError`，再导出 `RichTextEditor` |
| `library/rich-text/src/document.rs` | 块、叶子、标记、表格网格、位置、选区等内部数据类型及其基本操作；按块重组原文 |
| `library/rich-text/src/parse.rs` | Markdown（GFM）解析为带源范围的块；粘贴文本解析为块片段 |
| `library/rich-text/src/markdown_writer.rs` | `needs_html` 判定、块写回 Markdown、紧凑 GFM 表格、整篇序列化 |
| `library/rich-text/src/html.rs` | 旧版 Tiptap 段落级 HTML 的读入与写出 |
| `library/rich-text/src/editing.rs` | 编辑操作规划、事务、光标移动、选区范围与选中文本 |
| `library/rich-text/src/session.rs` | 编辑会话：撤销重做、输入合并、组合态、只读、`edited_source` |
| `library/rich-text/src/search.rs` | 查找与替换引擎 |
| `library/rich-text/src/editor.rs` | `RichTextEditor` 实体：打开、渲染、命中、键盘鼠标、事件 |
| `library/rich-text/src/input.rs` | `EntityInputHandler` 实现（输入法） |
| `library/rich-text/src/table.rs` | 表格占位图、旧 HTML 表格读写、单元格选区、Tab 导航、行列与合并拆分 |
| `library/rich-text/src/table_view.rs` | 需 HTML 表达的表格（跨行跨列）渲染 |
| `library/rich-text/tests/editor.rs` | 视图、选区、只读、复制的集成测试 |
| `library/rich-text/tests/ime.rs` | 输入法协议集成测试 |
| `library/rich-text/tests/interaction.rs` | 链接、图片、任务列表、粘贴的集成测试 |
| `library/rich-text/tests/table.rs` | 复杂表格的集成测试 |
| `library/rich-text/tests/fixtures/*.md` | 往返夹具（见任务 2、任务 4） |
| `library/rich-text/examples/editor.rs` | 人工验收窗口：打开文件、输入法、高 DPI |
| `library/rich-text/examples/large_document.rs` | 10 万字文档与长表格的性能测量窗口 |

## 5. 数据流与架构

```
ui ──open(source)──▶ parse::parse_document ──▶ SourceDocument
                                                 blocks: [Block{id, gap_before, source, baseline, content}]
                                                 trailing, line_ending
                                                        │
                                                        ▼
                                                 EditSession（选区、UndoHistory<Transaction>、组合、只读、序列化缓存）
  键盘/鼠标（editor.rs）──EditOperation──▶ editing::plan ──Transaction──▶ editing::apply ──▶ markdown_writer::serialize
  输入法（input.rs）──compose / commit──────────────┘                                          │
  表格（table.rs）、查找（search.rs）──Transaction──▶ EditSession::apply_planned                │
                                                        │                                       ▼
                                                        ▼                          edited_source() → ui → text::TextSource::encode_edit → app 保存
  editor.rs 渲染：BlockContent → Kit BlockNode（叶子键）→ gpui list → collect_leaf_geometry → 光标、选区装饰、IME 边界
  事件：Changed / LinkActivated(href) / ImageRequested → ui
```

序列化规则：首个输出的块写文档首块的块前间隔，其余块写自身的块前间隔；原始块写原文切片，其他块写 `markdown_writer::write_block` 的结果；内容为空的段落块连同其间隔不输出；最后写 `trailing`。无人编辑时所有块都是原始块，输出与输入逐字节相同。撤销把块内容恢复为 baseline 后，块重新成为原始块，`edited_source` 回到 `None`。

## 6. 任务

### 任务 1　脚手架、契约与共享内部类型

- **目的**　固定公共契约和全部跨文件内部签名，使后续任务按文件并行实施；确认解析器依赖已登记，并锁定单一 GPUI 来源。缺少它，后续任务会在同一文件上冲突或各自发明接口。
- **前置**　theme 施工单任务 1（脚手架）已合入：根 `[workspace.dependencies]` 已有 `gpui-kit`、`theme`、`rich-text`、`tracing`、`markdown`、`html5ever`、`markup5ever_rcdom`、`unicode-segmentation`。
- **文件**
  - 修改 `Cargo.lock`：由 `cargo build -p rich-text` 生成的增量。
  - 修改 `library/rich-text/Cargo.toml`：完整内容见步骤 2。
  - 修改 `library/rich-text/src/rich_text.rs`：完整内容见步骤 3。
  - 修改 `library/rich-text/src/contracts.rs`：公共契约。
  - 创建 `library/rich-text/src/{document,parse,markdown_writer,html,editing,session,search,editor,input,table,table_view}.rs`：类型声明与桩函数。
- **接口**
  - 公共契约（`contracts.rs`，与规格一致；派生是为了让宿主和测试能比较、复制事件）：

    ```rust
    pub use crate::editor::RichTextEditor;

    #[derive(Clone, Debug, PartialEq, Eq)]
    #[non_exhaustive]
    pub enum EditorEvent {
        Changed,
        LinkActivated(String),
        ImageRequested(String),
        PasteRequested { text: Option<String>, paths: Vec<std::path::PathBuf> },
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[non_exhaustive]
    pub enum EditError {
        UnsupportedStructure,
        InvalidEdit,
        ReadOnly,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[non_exhaustive]
    pub enum InlineMark { Bold, Italic, Strike, Code, Underline, Highlight, Superscript, Subscript }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[non_exhaustive]
    pub enum BlockStyle { Paragraph, Heading(u8), CodeBlock }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[non_exhaustive]
    pub enum ListStyle { Bullet, Ordered, Task }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[non_exhaustive]
    pub enum TextAlignment { Left, Center, Right, Justify }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[non_exhaustive]
    pub enum TableCommand {
        InsertRowBefore, InsertRowAfter, DeleteRow,
        InsertColumnBefore, InsertColumnAfter, DeleteColumn,
        MergeCells, SplitCell, DeleteTable,
    }

    #[derive(Clone, Debug, PartialEq)]
    #[non_exhaustive]
    pub enum EditorCommand {
        ToggleMark(InlineMark),
        SetBlockType(BlockStyle),
        ToggleQuote,
        ToggleList(ListStyle),
        SetAlignment(Option<TextAlignment>),
        ToggleTask,
        Undo,
        Redo,
        InsertText(String),
        InsertMarkdown(String),
        InsertImage { source: String, alt: String },
        InsertTable { rows: usize, columns: usize },
        Table(TableCommand),
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[non_exhaustive]
    pub struct SearchSummary { pub matches: usize, pub current: Option<usize> }

    impl std::fmt::Display for EditError {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result;
    }
    impl std::error::Error for EditError {}
    ```

    `Display` 依次输出 `unsupported structure`、`invalid edit`、`read only`，只用于日志与调试，不是界面文案。失败到变体的映射：解析失败、源范围不连续、叶子数超过 `LEAF_INDEX_LIMIT`、无法建模的旧 HTML 表格、写回器无法序列化 → `UnsupportedStructure`；位置失效、偏移不在字符边界、操作不适用于当前选区 → `InvalidEdit`；只读时的修改 → `ReadOnly`。

  - `RichTextEditor`（`editor.rs`，签名与规格一致；`Focusable` 不在规格草图中，见待定问题）：

    ```rust
    pub struct RichTextEditor {
        focus_handle: FocusHandle,
    }

    impl RichTextEditor {
        pub fn open(source: &str, window: &mut Window, cx: &mut App) -> Result<Entity<Self>, EditError>;
        pub fn edited_source(&self) -> Option<&str>;
        pub fn set_read_only(&mut self, read_only: bool, cx: &mut Context<Self>);
        pub fn has_opaque_blocks(&self) -> bool;
        pub fn execute(&mut self, command: EditorCommand, window: &mut Window, cx: &mut Context<Self>) -> Result<(), EditError>;
        pub fn find(&mut self, query: &str, case_sensitive: bool, forward: bool, cx: &mut Context<Self>) -> SearchSummary;
        pub fn replace_current(&mut self, query: &str, replacement: &str, case_sensitive: bool, cx: &mut Context<Self>) -> Result<SearchSummary, EditError>;
        pub fn replace_all(&mut self, query: &str, replacement: &str, case_sensitive: bool, cx: &mut Context<Self>) -> Result<usize, EditError>;
        pub fn provide_image(&mut self, source: &str, image: std::sync::Arc<Image>, cx: &mut Context<Self>);
    }

    impl EventEmitter<EditorEvent> for RichTextEditor {}
    impl Focusable for RichTextEditor {
        fn focus_handle(&self, cx: &App) -> FocusHandle;
    }
    impl Render for RichTextEditor {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement;
    }
    ```

    桩行为：`open` 返回 `Err(EditError::UnsupportedStructure)`；`edited_source` 返回 `None`；`set_read_only` 不做事；`has_opaque_blocks` 返回 `false`；`execute` 返回 `Err(EditError::InvalidEdit)`；三个查找方法返回 `SearchSummary { matches: 0, current: None }` 或 `Ok(0)`；`provide_image` 不做事；`render` 返回 `div()`；`focus_handle` 返回字段克隆。未使用的参数临时加下划线前缀，由实现该函数的任务去掉。

  - `input.rs`：`impl EntityInputHandler for RichTextEditor`，八个必需方法全部为空实现（返回 `None` 或什么也不做），供任务 7 安装输入处理器时编译通过。

  - `document.rs`（以下结构体字段一律 `pub(crate)`；除 `BlockId::next` 与 `leaf_key` 外，方法体为桩）：

    ```rust
    pub(crate) const LEAF_INDEX_LIMIT: u32 = 1 << 20;
    pub(crate) const OBJECT_REPLACEMENT: char = '\u{FFFC}';

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub(crate) struct BlockId(pub(crate) u64);
    impl BlockId {
        pub(crate) fn next() -> BlockId;
    }
    pub(crate) fn leaf_key(block: BlockId, leaf: u32) -> u64;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum LineEnding { Lf, CrLf }

    #[derive(Clone, Debug)]
    pub(crate) struct SourceDocument {
        pub(crate) original: String,
        pub(crate) blocks: Vec<Block>,
        pub(crate) trailing: String,
        pub(crate) line_ending: LineEnding,
    }

    #[derive(Clone, Debug)]
    pub(crate) struct Block {
        pub(crate) id: BlockId,
        pub(crate) gap_before: String,
        pub(crate) source: Option<std::ops::Range<usize>>,
        pub(crate) baseline: Option<std::sync::Arc<BlockContent>>,
        pub(crate) content: BlockContent,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub(crate) enum BlockContent {
        Paragraph(Leaf),
        Heading { level: u8, text: Leaf },
        CodeBlock { fence: Option<String>, info: String, text: Leaf },
        Quote(Vec<BlockContent>),
        List(List),
        Table(TableGrid),
        ThematicBreak,
        Opaque(Opaque),
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub(crate) struct Leaf {
        pub(crate) text: String,
        pub(crate) marks: Vec<MarkSpan>,
        pub(crate) atoms: Vec<Atom>,
        pub(crate) align: Option<Align>,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub(crate) struct MarkSpan { pub(crate) range: std::ops::Range<usize>, pub(crate) mark: Mark }

    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub(crate) enum Mark {
        Bold, Italic, Strike, Code, Underline, Highlight, Superscript, Subscript,
        Link { href: String, title: Option<String> },
    }

    #[derive(Clone, Debug, PartialEq)]
    pub(crate) struct Atom {
        pub(crate) src: String,
        pub(crate) alt: String,
        pub(crate) title: Option<String>,
        pub(crate) width: Option<String>,
        pub(crate) height: Option<String>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Align { Left, Center, Right, Justify }

    #[derive(Clone, Debug, PartialEq)]
    pub(crate) struct List {
        pub(crate) ordered: bool,
        pub(crate) start: u32,
        pub(crate) spread: bool,
        pub(crate) marker: char,
        pub(crate) items: Vec<ListItem>,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub(crate) struct ListItem { pub(crate) checked: Option<bool>, pub(crate) children: Vec<BlockContent> }

    #[derive(Clone, Debug, PartialEq)]
    pub(crate) struct TableGrid { pub(crate) rows: Vec<TableRow>, pub(crate) column_aligns: Vec<Option<Align>> }

    #[derive(Clone, Debug, PartialEq)]
    pub(crate) struct TableRow { pub(crate) cells: Vec<TableCell> }

    #[derive(Clone, Debug, PartialEq)]
    pub(crate) struct TableCell {
        pub(crate) header: bool,
        pub(crate) row_span: u32,
        pub(crate) col_span: u32,
        pub(crate) col_widths: Option<Vec<u32>>,
        pub(crate) align: Option<Align>,
        pub(crate) paragraphs: Vec<Leaf>,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub(crate) struct Opaque { pub(crate) reason: OpaqueReason, pub(crate) raw: String }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum OpaqueReason { FrontMatter, Definition, Footnote, RawHtml, InlineHtml, LegacyTable, Unsupported }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct Position { pub(crate) block: BlockId, pub(crate) leaf: u32, pub(crate) offset: usize }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct Selection { pub(crate) anchor: Position, pub(crate) head: Position }

    impl Leaf {
        pub(crate) fn plain(text: &str) -> Leaf;
        pub(crate) fn len(&self) -> usize;
        pub(crate) fn is_empty(&self) -> bool;
        pub(crate) fn marks_at(&self, offset: usize) -> Vec<Mark>;
        pub(crate) fn slice(&self, range: std::ops::Range<usize>) -> Result<Leaf, EditError>;
        pub(crate) fn splice(&mut self, range: std::ops::Range<usize>, insert: Leaf) -> Result<(), EditError>;
        pub(crate) fn set_mark(&mut self, range: std::ops::Range<usize>, mark: Mark, enabled: bool) -> Result<(), EditError>;
    }
    impl BlockContent {
        pub(crate) fn leaves(&self) -> Vec<&Leaf>;
        pub(crate) fn leaf_mut(&mut self, index: u32) -> Option<&mut Leaf>;
    }
    impl Block {
        pub(crate) fn new(content: BlockContent, gap_before: String) -> Block;
        pub(crate) fn with_content(&self, content: BlockContent) -> Block;
        pub(crate) fn is_pristine(&self) -> bool;
    }
    impl Selection {
        pub(crate) fn caret(position: Position) -> Selection;
        pub(crate) fn is_collapsed(&self) -> bool;
    }
    impl SourceDocument {
        pub(crate) fn index_of(&self, id: BlockId) -> Option<usize>;
        pub(crate) fn block(&self, id: BlockId) -> Option<&Block>;
        pub(crate) fn leaf(&self, position: Position) -> Option<&Leaf>;
        pub(crate) fn compare(&self, left: Position, right: Position) -> Option<std::cmp::Ordering>;
        pub(crate) fn ordered(&self, selection: &Selection) -> Option<(Position, Position)>;
        pub(crate) fn first_position(&self) -> Option<Position>;
        pub(crate) fn replace_blocks(&mut self, at: usize, remove: usize, insert: Vec<Block>) -> Result<Vec<Block>, EditError>;
        pub(crate) fn reassemble(&self, write_edited: impl Fn(&BlockContent) -> Result<String, EditError>) -> Result<String, EditError>;
        pub(crate) fn has_legacy_table(&self) -> bool;
        pub(crate) fn ensure_editable_leaf(&mut self) -> Result<(), EditError>;
    }
    ```

  - `parse.rs`：

    ```rust
    pub(crate) fn parse_document(source: &str) -> Result<SourceDocument, EditError>;
    pub(crate) fn parse_fragment(text: &str) -> Result<Vec<BlockContent>, EditError>;
    ```

  - `markdown_writer.rs`：

    ```rust
    pub(crate) fn needs_html(content: &BlockContent) -> bool;
    pub(crate) fn write_block(content: &BlockContent, line_ending: LineEnding) -> Result<String, EditError>;
    pub(crate) fn serialize(document: &SourceDocument) -> Result<String, EditError>;
    ```

  - `html.rs`（`Handle` 为 `markup5ever_rcdom::Handle`）：

    ```rust
    pub(crate) fn parse_legacy_block(raw: &str) -> Option<BlockContent>;
    pub(crate) fn write_html_block(content: &BlockContent) -> Result<String, EditError>;
    pub(crate) fn parse_fragment_nodes(raw: &str) -> Result<Vec<Handle>, EditError>;
    pub(crate) fn leaf_from_element(element: &Handle) -> Option<Leaf>;
    pub(crate) fn write_leaf_html(leaf: &Leaf) -> String;
    pub(crate) fn escape_text(value: &str) -> String;
    pub(crate) fn escape_attribute(value: &str) -> String;
    ```

  - `editing.rs`（结构体字段 `pub(crate)`）：

    ```rust
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Direction { Backward, Forward }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Granularity { Grapheme, Word, Leaf, Document }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum BlockType { Paragraph, Heading(u8), CodeBlock }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum ListType { Bullet, Ordered, Task }

    #[derive(Clone, Debug, PartialEq)]
    pub(crate) enum EditOperation {
        InsertText(String),
        Delete(Direction, Granularity),
        SplitBlock,
        InsertHardBreak,
        ToggleMark(Mark),
        SetBlockType(BlockType),
        ToggleQuote,
        ToggleList(ListType),
        SetAlign(Option<Align>),
        ToggleTask { block: BlockId, leaf: u32 },
        InsertFragment(Vec<BlockContent>),
        ReplaceRange { block: BlockId, leaf: u32, range: std::ops::Range<usize>, text: String },
    }

    #[derive(Clone, Debug)]
    pub(crate) struct Transaction {
        pub(crate) at: usize,
        pub(crate) removed: Vec<Block>,
        pub(crate) inserted: Vec<Block>,
        pub(crate) selection_before: Selection,
        pub(crate) selection_after: Selection,
    }

    pub(crate) fn plan(document: &SourceDocument, selection: &Selection, stored_marks: Option<&[Mark]>, operation: EditOperation) -> Result<Transaction, EditError>;
    pub(crate) fn apply(document: &mut SourceDocument, transaction: &Transaction, forward: bool) -> Result<(), EditError>;
    pub(crate) fn move_position(document: &SourceDocument, position: Position, direction: Direction, granularity: Granularity) -> Position;
    pub(crate) fn word_selection(document: &SourceDocument, position: Position) -> Selection;
    pub(crate) fn selection_ranges(document: &SourceDocument, selection: &Selection) -> Vec<(BlockId, u32, std::ops::Range<usize>)>;
    pub(crate) fn selected_text(document: &SourceDocument, selection: &Selection) -> String;
    ```

  - `session.rs`：

    ```rust
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct Splice { pub(crate) at: usize, pub(crate) removed: usize, pub(crate) inserted: usize }

    #[derive(Clone, Debug, PartialEq)]
    pub(crate) enum SessionChange { Unchanged, Selection, Display(BlockId), Content(Vec<Splice>) }

    #[derive(Clone, Debug, PartialEq)]
    pub(crate) struct Composition {
        pub(crate) position: Position,
        pub(crate) replaced: std::ops::Range<usize>,
        pub(crate) text: String,
        pub(crate) selected: Option<std::ops::Range<usize>>,
    }

    pub(crate) struct EditSession {
        document: SourceDocument,
        selection: Selection,
        stored_marks: Option<Vec<Mark>>,
        history: gpui_kit::base::UndoHistory<Transaction>,
        typing_end: Option<Position>,
        composition: Option<Composition>,
        read_only: bool,
        serialized: String,
        edited: bool,
    }

    impl EditSession {
        pub(crate) fn new(document: SourceDocument) -> Result<EditSession, EditError>;
        pub(crate) fn document(&self) -> &SourceDocument;
        pub(crate) fn selection(&self) -> Selection;
        pub(crate) fn set_selection(&mut self, selection: Selection) -> SessionChange;
        pub(crate) fn read_only(&self) -> bool;
        pub(crate) fn set_read_only(&mut self, read_only: bool) -> SessionChange;
        pub(crate) fn edit(&mut self, operation: EditOperation) -> Result<SessionChange, EditError>;
        pub(crate) fn apply_planned(&mut self, transaction: Transaction) -> Result<SessionChange, EditError>;
        pub(crate) fn undo(&mut self) -> Result<SessionChange, EditError>;
        pub(crate) fn redo(&mut self) -> Result<SessionChange, EditError>;
        pub(crate) fn compose(&mut self, text: &str, selected: Option<std::ops::Range<usize>>) -> Result<SessionChange, EditError>;
        pub(crate) fn commit_composition(&mut self, text: Option<&str>) -> Result<SessionChange, EditError>;
        pub(crate) fn cancel_composition(&mut self) -> SessionChange;
        pub(crate) fn composition(&self) -> Option<&Composition>;
        pub(crate) fn display_leaf(&self, block: BlockId, leaf: u32) -> Option<std::borrow::Cow<'_, Leaf>>;
        pub(crate) fn edited_source(&self) -> Option<&str>;
    }
    ```

    桩：`new` 返回 `Err(EditError::InvalidEdit)`，其余返回 `Unchanged`、`None` 或 `Err(EditError::InvalidEdit)`。

  - `search.rs`：

    ```rust
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct SearchQuery { pub(crate) text: String, pub(crate) case_sensitive: bool }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct SearchMatch { pub(crate) block: BlockId, pub(crate) leaf: u32, pub(crate) range: std::ops::Range<usize> }
    pub(crate) fn find(document: &SourceDocument, query: &SearchQuery) -> Vec<SearchMatch>;
    pub(crate) fn plan_replace(document: &SourceDocument, selection: &Selection, query: &SearchQuery, matches: &[SearchMatch], replacement: &str) -> Result<Transaction, EditError>;
    ```

  - `table.rs`：

    ```rust
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct TableMap { pub(crate) width: usize, pub(crate) height: usize, pub(crate) slots: Vec<(usize, usize)> }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum TableOperation {
        InsertRowBefore, InsertRowAfter, DeleteRow,
        InsertColumnBefore, InsertColumnAfter, DeleteColumn,
        MergeCells, SplitCell, DeleteTable,
    }
    #[derive(Clone, Debug)]
    pub(crate) enum TabTarget { Move(Position), Plan(Transaction) }
    pub(crate) fn parse_table_html(raw: &str) -> Result<TableGrid, EditError>;
    pub(crate) fn write_table_html(grid: &TableGrid) -> Result<String, EditError>;
    pub(crate) fn table_map(grid: &TableGrid) -> Result<TableMap, EditError>;
    pub(crate) fn cell_selection(document: &SourceDocument, selection: &Selection) -> Option<(BlockId, Vec<u32>)>;
    pub(crate) fn tab_target(document: &SourceDocument, selection: &Selection, forward: bool) -> Option<TabTarget>;
    pub(crate) fn plan_table_operation(document: &SourceDocument, selection: &Selection, operation: TableOperation) -> Result<Transaction, EditError>;
    ```

  - `table_view.rs`（`RenderContext` 为 `gpui_kit::base::text::editor_host::RenderContext`）：

    ```rust
    pub(crate) fn render_table(grid: &TableGrid, block: BlockId, selected_leaves: &[u32], render_context: &RenderContext, window: &mut Window, cx: &mut App) -> AnyElement;
    ```

    桩返回 `div().into_any_element()`。
- **步骤**
  1. 确认根 `Cargo.toml` 的 `[workspace.dependencies]` 已有下列四行（由 theme 施工单 T1 提供，版本与 GPUI Kit 0.12.0 锁文件中的版本一致，不引入新包）。缺少任何一行时停止，上报 theme 模块负责人，不要自行修改根 `Cargo.toml`：

     ```toml
     markdown = { version = "=1.0.0", default-features = false }
     html5ever = "=0.27.0"
     markup5ever_rcdom = "=0.3.0"
     unicode-segmentation = "1.12"
     ```

  2. 把 `library/rich-text/Cargo.toml` 写成：

     ```toml
     [package]
     name = "rich-text"
     version.workspace = true
     edition.workspace = true
     license.workspace = true
     publish.workspace = true

     [lib]
     path = "src/rich_text.rs"

     [dependencies]
     gpui-kit.workspace = true
     html5ever.workspace = true
     markdown.workspace = true
     markup5ever_rcdom.workspace = true
     theme.workspace = true
     tracing.workspace = true
     unicode-segmentation.workspace = true

     [dev-dependencies]
     gpui-kit = { workspace = true, features = ["test-support"] }
     ```

  3. 把 `src/rich_text.rs` 写成依次声明私有模块 `contracts`、`document`、`editing`、`editor`、`html`、`input`、`markdown_writer`、`parse`、`search`、`session`、`table`、`table_view`，最后一行 `pub use contracts::*;`。
  4. 在 `contracts.rs` 写入公共契约及 `Display`、`Error` 实现。
  5. 在各模块文件写入上面的类型与桩。`BlockId::next` 用 `static NEXT_BLOCK_ID: AtomicU64 = AtomicU64::new(1)` 与 `fetch_add(1, Ordering::Relaxed)` 实现；`leaf_key` 返回 `(block.0 << 20) | u64::from(leaf)`。`Leaf::len`、`Leaf::is_empty`、`Selection::caret`、`Selection::is_collapsed` 可直接给出真实实现，其余为桩：返回 `Result` 的给 `Err(EditError::InvalidEdit)`（`parse_table_html`、`write_table_html`、`write_html_block` 给 `Err(EditError::UnsupportedStructure)`），返回 `Option` 的给 `None`，返回 `Vec` 的给空集合，返回 `bool` 的给 `false`。
  6. 运行 `cargo build -p rich-text`，确认 `Cargo.lock` 中只有 `rich-text` 包的依赖列表变化：`git diff Cargo.lock` 不得出现新的 `[[package]]` 条目或任何版本号变化。若出现，撤销并检查版本要求是否与 Kit 锁定的版本一致。
  7. 把下面的 i18n 键表交给 `ui` 施工单（本任务不修改 `ui` 文件）。
- **代码草图**　`Display` 的写法：

  ```rust
  impl std::fmt::Display for EditError {
      fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
          formatter.write_str(match self {
              EditError::UnsupportedStructure => "unsupported structure",
              EditError::InvalidEdit => "invalid edit",
              EditError::ReadOnly => "read only",
          })
      }
  }
  ```
- **注意事项与陷阱**
  - Kit 以 `gpui` 为名依赖 `gpui-pre =0.3.15`；本包只写 `gpui-kit`。`use gpui_kit::*` 在启用 `test-support` 时会带入 GPUI 的 `test` 宏并遮蔽 Rust 的 `#[test]`，所有文件改为显式导入所需类型。
  - `markdown` 包 1.0.0 的 `Point::offset` 是字节偏移（Kit 的 `gpui-base` 以 `source.get(start.offset..end.offset)` 使用它）；任务 2 的测试会验证这一点。
  - `html5ever 0.27`、`markup5ever_rcdom 0.3` 是 Kit 渲染 HTML 时已用的版本；写别的版本会造成重复包。
  - 桩里的 `Display` 匹配不写 `_` 分支；`#[non_exhaustive]` 只影响其他 crate。
- **日志与 i18n**
  - 无日志：本任务只有声明与桩。
  - i18n：交给 `ui` 的键（格式同 [ui 多语言](../modules/ui.md#多语言)）。`master` 没有 `resources/i18n/` 目录，旧词典在 `master:packages/i18n/src/locales/{en,zhCn}.json` 与 `master:packages/nodes/textNode/i18n/{en,zhCn}.json`。

    | 键 | en | zh-CN | 旧键 |
    |---|---|---|---|
    | `error.rich_text.unsupported_structure` | This document contains content that rich text cannot edit faithfully. Switch to source to keep editing. | 文档包含富文本无法忠实编辑的内容，请切换到原文继续编辑。 | 相关：textNode `编辑器加载失败，可切换原文继续编辑`（语义不同，不复用文案） |
    | `error.rich_text.invalid_edit` | Failed to update text | 正文更新失败 | 复用 textNode `正文更新失败` |
    | `error.rich_text.read_only` | This document is read-only. | 文档为只读。 | 无 |

    当前公共接口中只有 `open` 的 `UnsupportedStructure` 会到达宿主；另两个键在宿主命令接口确定后启用（见待定问题）。
- **测试**　无新增测试。运行构建与依赖树检查。
- **完成条件**
  - `cargo build -p rich-text` 成功（允许 `dead_code` 警告）。
  - `cargo tree -p rich-text -e normal -d --locked | grep -E '^(gpui|markdown|html5ever|markup5ever)'` 无输出。
  - `cargo tree -p rich-text -e normal -i gpui-pre --locked` 只打印一棵以 `gpui-pre v0.3.15` 为根的树。
  - `git diff --stat Cargo.lock` 只显示 `Cargo.lock` 有少量增行，`git diff Cargo.lock | grep '^+name'` 无输出。

### 任务 2　块文档模型与源范围

- **目的**　把原文解析为带源范围的顶层块，使未编辑的块能逐字节写回。这是“无人编辑时字节相同”“改一段其他块不变”的基础；它不依赖 GPUI。
- **前置**　任务 1 的 `document.rs`、`parse.rs` 声明，`html::parse_legacy_block` 与 `table::parse_table_html` 桩。
- **文件**
  - 修改 `library/rich-text/src/document.rs`：实现任务 1 声明的全部方法，末尾加 `#[cfg(test)] mod tests`。
  - 修改 `library/rich-text/src/parse.rs`：实现 `parse_document`、`parse_fragment`，末尾加 `#[cfg(test)] mod tests`。
  - 创建 `library/rich-text/tests/fixtures/readme-mixed-html.md`：`master:README.md` 的逐字节副本。含 `<div align="center">` 包裹的 HTML 布局表、`<p align="center">` 徽章段、`<details>`、两张 GFM 表格、`./docs/images/...` 相对图片与远程徽章图片。这是公开的项目首页，不含密钥或个人隐私数据，不做删改。
  - 创建 `library/rich-text/tests/fixtures/docs-readme.md`：`master:docs/readme.md` 的逐字节副本（GFM 表格、相对链接、`text` 代码块；[text 规格](../modules/text.md#验收与测试) 指定的样本）。不做删改。
  - 创建 `library/rich-text/tests/fixtures/task-list-and-table.md`：`master:packages/skills/workflow/references/methods/assetDesign.md` 的逐字节副本（第 29–37 行起的 GFM 表格，第 160–164 行的任务列表）。不做删改。
  - 创建 `library/rich-text/tests/fixtures/complex-html-table.md`：按 `master` 的 `serializeBlocks` 输出构造的旧版复杂表格样本，内容见下方代码草图。`master` 中没有含 `rowspan` 的真实 Markdown 文档（`git grep -l rowspan master -- '*.md'` 无结果），因此按 `needsHtml` 的判定条件和 Tiptap 表格扩展的 `renderHTML` 形状构造：整张表在一行内，单元格带 `colspan`/`rowspan`，含跨行、跨列、一个双段落单元格和第 4 行的 `<th>`；其后是 `queueImages` 生成形式的附件图片路径。
- **接口**　实现任务 1 的 `document.rs` 与 `parse.rs` 签名，行为如下。
  - `Leaf::plain(text)`：剔除 `U+FFFC` 后的纯文本，无标记、无图片。
  - `Leaf::marks_at(offset)`：返回覆盖 `offset - 1` 处字符的标记；`offset == 0` 时返回覆盖首字符的标记，但不含 `Link`、`Code`。
  - `Leaf::slice(range)`：范围越界或不在字符边界返回 `InvalidEdit`；结果的标记范围平移到从 0 开始，`atoms` 只保留范围内 `U+FFFC` 对应的项，`align` 沿用。
  - `Leaf::splice(range, insert)`：用 `insert` 替换 `range`；按顺序删除被删 `U+FFFC` 对应的 `atoms` 项，插入 `insert.atoms`；平移其后的标记；最后规范化标记（按起点排序，同种且相邻或重叠的合并，空范围删除）。校验失败返回 `InvalidEdit` 且不修改自身。
  - `Leaf::set_mark(range, mark, enabled)`：在范围内添加或移除标记；添加 `Superscript` 时先移除同范围的 `Subscript`，反之亦然（与 `master` 工具栏 `unsetSubscript().toggleSuperscript()` 一致）。
  - `BlockContent::leaves()`：按文档顺序列出叶子：段落、标题、代码块各一个；引用、列表项递归；表格按行优先、单元格内段落顺序；`ThematicBreak`、`Opaque` 没有叶子。`leaf_mut(index)` 用同一顺序。
  - `Block::new` 分配新 `BlockId`，`source`、`baseline` 为 `None`。`with_content` 保留 `id`、`gap_before`、`source`、`baseline`，只换内容。`is_pristine` 为 `source.is_some()` 且 `baseline` 与 `content` 相等。
  - `SourceDocument::compare` 先比较块下标，再比较叶子号与偏移；`ordered` 返回 `(起点, 终点)`；任一位置失效返回 `None`。
  - `replace_blocks(at, remove, insert)`：越界返回 `InvalidEdit`；返回被移除的块。若替换发生在下标 0 且插入非空，新首块接管原首块的 `gap_before`，被保留下来的原首块（若仍在文档中）的间隔改为两个换行（按 `line_ending`）。
  - `reassemble(write_edited)`：按第 5 节的序列化规则拼接；原始块写 `original[source]`，否则调用 `write_edited`；内容为空的 `Paragraph` 块（叶子为空且无图片）连同间隔不输出；无块时只输出 `trailing`。
  - `has_legacy_table`：任一块为 `Opaque` 且原因是 `LegacyTable` 时为真。
  - `ensure_editable_leaf`：文档没有任何叶子时，在末尾追加一个空 `Paragraph` 块（按上一条规则它不参与输出）。
  - `parse_document(source)`：返回块序列；每块的 `source` 为该顶层节点的字节范围，`baseline` 为解析出的内容；`trailing` 为最后一块之后的原文；`line_ending` 在原文含 `\r\n` 时为 `CrLf`，否则 `Lf`。叶子文本中的 `\r\n` 统一为 `\n`。
  - `parse_fragment(text)`：用同一映射把粘贴文本解析为内容列表，丢弃源范围。
- **步骤**
  1. 阅读 `master:packages/ext/md/src/markdownContent.ts` 的 `captureSourceBlocks`、`mergeSourceBlocks`、`joinSourceBlocks`，以及 `master:packages/ext/md/src/markdownExtensions.ts` 的 `parseMarkdownContent`。保留：按顶层块保留原文与块间空白、链接定义随相邻空白保留、原始图片 `src`、旧 `taskItem` 的勾选语义。丢弃：`marked` 词法器与“去掉标记后比对文字”的对齐启发式（本实现直接用源范围，无需对齐）、DOMPurify 与 DOM。有意改变：`master` 先把 `\r\n` 统一为 `\n` 再按块拼回；本实现对原始块直接切原文，CRLF 原样保留。
  2. 在 `document.rs` 实现 `Leaf`、`BlockContent`、`Block`、`Selection`、`SourceDocument` 的方法。
  3. 在 `parse.rs` 用 `markdown::to_mdast(source, &options)` 解析，`options` 为 `ParseOptions { constructs: Constructs { frontmatter: true, ..Constructs::gfm() }, ..ParseOptions::gfm() }`；返回 `Err` 时得到 `UnsupportedStructure`。
  4. 在 `parse.rs` 先收集所有 `Definition` 节点（按 `identifier` 小写）供引用式链接、图片解析；再逐个处理根节点的直接子节点：取 `position` 的起止 `offset`；前一块终点到本块起点之间的原文成为本块 `gap_before`（首块即前导文本）；起点小于前一块终点、或切片不在字符边界时返回 `UnsupportedStructure`。
  5. 按下表映射节点；任一嵌套节点落到“原样”时，整个顶层块成为 `Opaque`，`raw` 为该块原文切片，原因取第一个遇到的原因。

     | mdast 节点 | 结果 |
     |---|---|
     | `Paragraph` | `Paragraph(Leaf)` |
     | `Heading { depth }` | `Heading { level: depth, text }` |
     | `Code { lang, meta, value }` | `CodeBlock`：`info` 为 `lang` 与 `meta` 以空格连接；`fence` 为源切片首行开头连续的 `` ` `` 或 `~`，缩进代码块为 `None`；`text` 为 `value` |
     | `Blockquote` | `Quote(children)` |
     | `List { ordered, start, spread }` | `List`：`start` 缺省为 1；`marker` 取首个列表项源切片的第一个非空白字符（无序为 `-`、`*`、`+`），有序为数字后的 `.` 或 `)` |
     | `ListItem { checked }` | `ListItem { checked, children }` |
     | `Table { align }` | `Table(TableGrid)`：第 0 行单元格 `header: true`，其余 `false`；跨度均为 1；每格一个段落；单元格 `align` 等于列对齐 |
     | `ThematicBreak` | `ThematicBreak` |
     | `Html`（块级），去前导空白后以 `<table`（不区分大小写）开头 | `table::parse_table_html(value)`；成功为 `Table`，失败为原样（`LegacyTable`） |
     | `Html`（块级），其他 | `html::parse_legacy_block(value)`；`Some` 用其结果，`None` 为原样（`RawHtml`） |
     | `Yaml`、`Toml` | 原样（`FrontMatter`） |
     | `Definition` | 原样（`Definition`） |
     | `FootnoteDefinition` | 原样（`Footnote`） |
     | 其他块节点 | 原样（`Unsupported`） |
     | 行内 `Text` | 追加文本 |
     | `Emphasis`、`Strong`、`Delete`、`InlineCode` | `Italic`、`Bold`、`Strike`、`Code` 标记（`InlineCode` 的文本即其 `value`） |
     | `Link`、`LinkReference` | `Link { href, title }` 标记；引用找不到定义时为原样（`Unsupported`） |
     | `Image`、`ImageReference` | 追加 `U+FFFC` 与一个 `Atom`（`src` 为 `url` 原值，宽高为 `None`） |
     | `Break` | 追加 `\n` |
     | 行内 `Html` | 原样（`InlineHtml`） |
     | 其他行内节点 | 原样（`Unsupported`） |

  6. 在 `parse.rs` 统计叶子数，任一块超过 `LEAF_INDEX_LIMIT` 返回 `UnsupportedStructure`。
  7. 用 `git -C <主检出路径> show master:<路径> > <夹具路径>` 复制三份真实夹具，按代码草图写入构造夹具。
- **代码草图**　`complex-html-table.md` 的完整内容（共 7 行，以换行结尾；表格是第 5 行这一整行）：

  ```markdown
  # 镜头清单

  下表来自旧版富文本编辑器保存的文档。

  <table style="min-width: 75px"><colgroup><col style="min-width: 25px"><col style="min-width: 25px"><col style="min-width: 25px"></colgroup><tbody><tr><th colspan="1" rowspan="1"><p>镜号</p></th><th colspan="2" rowspan="1"><p>画面与机位</p></th></tr><tr><td colspan="1" rowspan="2"><p>1</p></td><td colspan="1" rowspan="1"><p>远景</p><p>人物入画</p></td><td colspan="1" rowspan="1"><p>固定</p></td></tr><tr><td colspan="1" rowspan="1"><p>近景</p></td><td colspan="1" rowspan="1"><p><u>推</u></p></td></tr><tr><th colspan="1" rowspan="1"><p>合计</p></th><td colspan="2" rowspan="1"><p>2 个镜头</p></td></tr></tbody></table>

  ![示意图](../assets/documentAttachments/3f2a9c1e-5b7d-4e8a-9c0f-1a2b3c4d5e6f.png)
  ```
- **注意事项与陷阱**
  - 只取根节点直接子节点的范围；嵌套节点的位置只用于读取文本，不切分块。
  - `ListItem` 的源切片首字符可能是缩进空格，跳过空白再取标记字符。
  - 夹具必须是字节副本：用 `git show` 重定向，不要用编辑器另存；Windows 检出时确认没有换行转换（CRLF 情形在测试中由 LF 夹具替换生成）。
  - 不要把 HTML 块内容送进 Markdown 行内解析；块级 `Html` 的 `value` 原样交给 `html` 或 `table` 模块。
  - 本任务完成时 `html::parse_legacy_block` 与 `table::parse_table_html` 仍是桩，所以 `complex-html-table.md` 的表格是 `LegacyTable` 原样块；测试按此编写，任务 4、11 合入后同样成立（见各测试的断言范围）。
- **日志与 i18n**
  - `parse_document` 结束时记录 `tracing::debug!(blocks, opaque_blocks, bytes, duration_ms, "rich text parsed")`；返回 `UnsupportedStructure` 时记录 `tracing::debug!(reason, "rich text parse refused")`，`reason` 取 `"parse_failed"`、`"overlapping_blocks"`、`"leaf_limit"`。不记录文本。
  - 无 i18n：错误变体沿用任务 1 的键。
- **测试**（`parse.rs` 与 `document.rs` 的 `mod tests`，夹具用 `include_str!("../tests/fixtures/<名>.md")`）
  - `unedited_fixtures_reassemble_to_identical_bytes`：四份夹具、把 `docs-readme.md` 的 `\n` 替换为 `\r\n` 的变体、空串、只有空白、以 `U+FEFF` 开头的文本，`reassemble` 的结果与输入逐字节相同（闭包返回 `Err`，证明没有块需要写回器）。
  - `block_ranges_cover_source_in_order`：每份夹具的块按 `source` 递增且互不重叠，间隔加切片加 `trailing` 等于原文；含中文的切片在字符边界上。
  - `raw_html_blocks_are_opaque`：`readme-mixed-html.md` 中 `<div align="center">` 与 `<p align="center">` 块是 `RawHtml` 原样块。
  - `legacy_table_block_is_opaque_until_table_parser_accepts_it`：`complex-html-table.md` 的第 3 块为 `Opaque(LegacyTable)` 或 `Table`，第 4 块的图片 `Atom::src` 等于 `../assets/documentAttachments/3f2a9c1e-5b7d-4e8a-9c0f-1a2b3c4d5e6f.png`。
  - `gfm_table_becomes_grid`：`task-list-and-table.md` 的首个表格为 `Table`，首行全为表头，列数与源一致。
  - `task_items_keep_checked_state`：同一夹具的任务列表项 `checked == Some(false)`。
  - `front_matter_definitions_and_inline_html_are_opaque`：内联文本 `"---\ntitle: a\n---\n\n[x]: https://example.com\n\n文字 <u>下</u>\n"` 依次得到 `FrontMatter`、`Definition`、`InlineHtml`。
  - `line_ending_is_detected`：含 `\r\n` 时为 `CrLf`，否则 `Lf`。
  - `leaf_splice_keeps_marks_and_atoms`、`leaf_slice_rejects_non_char_boundaries`、`set_mark_keeps_super_and_subscript_exclusive`：`Leaf` 的基本操作。
  - `replace_blocks_moves_leading_gap_to_new_first_block`。
- **完成条件**　`cargo test -p rich-text --lib -- parse::tests document::tests` 报告 12 passed，0 failed；`cargo build -p rich-text` 成功。

### 任务 3　Markdown 写回与结构判定

- **目的**　把改动过的块写回紧凑、可再解析的 Markdown，并按旧版规则判定哪些块必须写成 HTML。缺少它，编辑后无法保存。
- **前置**　任务 2 的数据类型方法与 `parse_document`；任务 1 的 `html::write_html_block` 桩。
- **文件**　修改 `library/rich-text/src/markdown_writer.rs`：实现三个函数，末尾加 `#[cfg(test)] mod tests`。
- **接口**　实现任务 1 的签名：
  - `needs_html(content)`：移植 `master` 的 `needsHtml`。表格在以下任一成立时为真：任一行单元格数不等于首行；首行有非表头单元格或其他行有表头单元格；任一单元格跨度大于 1、有 `col_widths`、段落数不为 1、对齐不等于首行同列单元格的对齐；任一单元格或列对齐为 `Justify`；单元格叶子含 `\n`。任意叶子 `align` 为 `Center`、`Right` 或 `Justify`，或含 `Underline`、`Highlight`、`Superscript`、`Subscript` 标记时为真。对引用、列表递归判断。
  - `write_block(content, line_ending)`：`needs_html` 为真时返回 `html::write_html_block(content)`；否则写 Markdown（规则见步骤 2），最后若 `line_ending` 为 `CrLf` 把 `\n` 替换为 `\r\n`。`Opaque` 原样返回 `raw`。
  - `serialize(document)`：`document.reassemble(|content| write_block(content, document.line_ending))`。
- **步骤**
  1. 阅读 `master:packages/ext/md/src/markdownExtensions.ts` 的 `needsHtml`、`compactTable`、`serializeBlocks`，以及 `master:packages/nodes/textNode/src/markdownExtensions.ts` 的 `serializeMarkdown`。保留：`needsHtml` 的全部条件、紧凑表格、逐块写回。有意改变：`master` 的文本节点用 `serializeMarkdown` 整篇重写；本控件对文档和文本节点都只重写改动过的块，理由是规格要求保留未改原文。
  2. 在 `markdown_writer.rs` 实现写出规则：

     | 内容 | 写法 |
     |---|---|
     | 段落 | 行内内容 |
     | 标题 | `#` × 级别 + 空格 + 行内内容 |
     | 代码块 | 围栏取原 `fence`；为 `None` 或正文含同样长度的同字符行时，取比正文中最长连续 `` ` `` 多 1 且至少 3 个的 `` ` ``；格式为 围栏 + `info` + `\n` + 正文 + `\n` + 围栏 |
     | 引用 | 子块用 `\n\n` 连接后逐行加 `> `，空行写 `>` |
     | 列表 | 每项：标记 + 空格 + （`checked` 为 `Some` 时 `[ ] ` 或 `[x] `）+ 首个子块；后续子块与续行缩进“标记宽度 + 1”个空格；`spread` 为真时项与项之间、项内子块之间用空行，否则用单换行。无序标记用 `marker`，有序为 `start + 序号` 加 `marker` |
     | 表格 | 紧凑 GFM：每行 `"| " + 单元格.join(" | ") + " |"`；第 2 行为分隔行，列对齐无、左、中、右依次写 `---`、`:---`、`:---:`、`---:`；空单元格写成 `| |`；单元格内 `|` 写成 `\|` |
     | 分隔线 | `---` |
     | 原样块 | `raw` |

     行内规则：标记从外到内按 `Link`、`Bold`（`**`）、`Italic`（`*`）、`Strike`（`~~`）、`Code` 嵌套写出；`Code` 用比内容中最长连续反引号多 1 个的反引号包裹，内容首尾为反引号时两侧各加一个空格；链接写 `[文本](href)`，有 `title` 写 `[文本](href "title")`；图片写 `![alt](src)` 或带 `title`；`href`、`src` 含空格、`(`、`)`、`<`、`>` 时写成 `<...>`，其中 `<`、`>` 转义为 `\<`、`\>`；地址或标题中的换行写成 `%0A`、回车写成 `%0D`，不做其他百分号编码。非代码文本中的 `\`、`` ` ``、`*`、`_`、`~`、`[`、`]`、`<` 前加 `\`；叶子开头的 `#`、`>`、`-`、`+`、`=`，以及形如“数字后接 `.` 或 `)`”的开头加 `\`；`\n`（硬换行）写成 `\` + 换行，续行在列表与引用中按上级缩进。
  3. 在 `markdown_writer.rs` 实现 `serialize`。
- **注意事项与陷阱**
  - 写回器只服务改动过的块；不要为了“格式统一”改写原始块。
  - 有序列表序号从 `start` 递增，不要沿用源中的每项原序号。
  - 写出的 Markdown 必须能被 `parse::parse_fragment` 读回同样的内容（测试 `written_blocks_reparse_to_same_content` 保证）。
  - CRLF 替换只作用于写回器输出与新块的间隔，不碰原始块切片。
- **日志与 i18n**　无日志：纯函数、无状态变更，失败由调用方（任务 6）记录。无 i18n：错误沿用任务 1 的变体。
- **测试**（`markdown_writer.rs` 的 `mod tests`）
  - `editing_one_paragraph_keeps_other_blocks_byte_identical`：对 `complex-html-table.md` 与 `readme-mixed-html.md`，把首个 `Paragraph` 块换成 `with_content` 的新文字后 `serialize`；结果中除该块外，每个块的原文切片和间隔都按原顺序原样出现，复杂表格那一行和图片路径那一行与原文相同。
  - `gfm_table_writes_compact_rows`：三列两行、含居中列与空单元格的表格写成精确的期望字符串。
  - `inline_marks_write_markdown`：粗体、斜体、删除线、行内代码（含反引号）、带标题链接、带空格路径的图片。
  - `markdown_special_characters_are_escaped`：叶子开头 `# `、`1. `、`- ` 与正文中的 `*_[]` 被转义。
  - `code_block_fence_grows_past_content`、`lists_keep_marker_start_and_task_state`、`crlf_documents_write_crlf_in_edited_blocks`。
  - `needs_html_matches_legacy_rules`：逐条覆盖步骤 1 列出的表格条件、四种标记与三种对齐。
  - `written_blocks_reparse_to_same_content`：对四份夹具中所有非原样块，`write_block` 后经 `parse_fragment` 读回，内容与原内容相等（`needs_html` 为真的块跳过，由任务 4、11 覆盖）。
- **完成条件**　`cargo test -p rich-text --lib markdown_writer::tests` 报告 11 passed；`cargo build -p rich-text` 成功。

### 任务 4　旧版混合 HTML 块

- **目的**　旧 Tiptap 文档中带下划线、高亮、上下标或对齐的块以单行 HTML 保存；本任务让这些块可读、可编辑，并按旧格式写回。缺少它，这类块只能作为只读原样块。
- **前置**　任务 2 的数据类型方法；任务 1 的 `table::write_table_html` 桩。
- **文件**
  - 修改 `library/rich-text/src/html.rs`：实现任务 1 的七个函数，末尾加 `#[cfg(test)] mod tests`。
  - 创建 `library/rich-text/tests/fixtures/legacy-tiptap-marks.md`：按 `serializeBlocks` 输出构造（`master` 中没有此类真实样本），完整内容见代码草图。
- **接口**　实现任务 1 的签名：
  - `parse_fragment_nodes(raw)`：用 `html5ever::parse_fragment(RcDom::default(), ParseOpts::default(), QualName::new(None, ns!(html), local_name!("body")), Vec::new()).one(raw)` 解析，返回片段根 `html` 元素下的子节点（去掉只含空白的文本节点）。
  - `parse_legacy_block(raw)`：片段恰好含一个元素，且为 `p`、`h1`–`h6`、`ul`、`ol`、`blockquote`、`pre`、`hr` 之一，且整棵子树只含白名单标签与属性时，返回对应 `BlockContent`；否则 `None`。白名单：行内 `strong`/`b`→`Bold`，`em`/`i`→`Italic`，`s`/`del`/`strike`→`Strike`，`code`→`Code`，`u`→`Underline`，`mark`→`Highlight`，`sup`→`Superscript`，`sub`→`Subscript`，`a`（`href`、`title`、`target`、`rel`）→`Link`，`img`（`src`、`alt`、`title`、`width`、`height`）→`Atom`，`br`→`\n`；块级 `p`、`h1`–`h6` 只接受 `style`，且其中只能是 `text-align: left|center|right|justify`；`ul` 接受 `data-type="taskList"`；`ol` 接受 `start`；`li` 接受 `data-type="taskItem"` 与 `data-checked`，任务项内的 `label`、`input[type=checkbox]`、`span` 只用于读勾选状态并丢弃，内容取其后的 `div`；`pre` 内必须是一个 `code`，`code` 只接受 `class="language-<名>"`；文本中的 `&#10;` 由解析器还原为 `\n`。
  - `leaf_from_element(element)`：把一个元素的子节点转换为叶子（供表格单元格段落复用），遇到白名单外的内容返回 `None`。
  - `write_html_block(content)`：写出单行 HTML，元素与属性名和 Tiptap 一致：`<p>`（有对齐写 `<p style="text-align: center">`）、`<h2>`、`<strong>`、`<em>`、`<s>`、`<code>`、`<u>`、`<mark>`、`<sup>`、`<sub>`、`<a target="_blank" rel="noopener noreferrer nofollow" href="...">`、`<img src="..." alt="..." title="...">`、`<br>`、`<ul>`、`<ol start="3">`（`start` 为 1 时不写）、`<li><p>...</p></li>`、任务列表 `<ul data-type="taskList"><li data-checked="true" data-type="taskItem"><label><input type="checkbox" checked="checked"><span></span></label><div><p>...</p></div></li></ul>`、`<blockquote>`、`<pre><code class="language-x">...</code></pre>`、`<hr>`。`Table` 委托 `table::write_table_html`。最后把输出中的 `\n` 全部替换为 `&#10;`。
  - `write_leaf_html(leaf)`：只写叶子的行内 HTML（不含外层 `<p>`）。
  - `escape_text`：`&`→`&amp;`、`<`→`&lt;`、`>`→`&gt;`；`escape_attribute` 另把 `"` 转为 `&quot;`。
- **步骤**
  1. 阅读 `master:packages/ext/md/src/markdownExtensions.ts` 的 `parseMarkdownContent`（`pre`、`taskItem`、`taskList` 的规整）、`serializeBlocks`（`replaceAll("\n", "&#10;")`），以及 `master:packages/ext/md/src/markdownContent.ts` 的 `markdownDom`（只保留 `text-align` 样式、多字节百分号序列还原）。保留：可读入的结构、勾选状态、对齐、单行写出与 `&#10;`。丢弃：DOMPurify、`rel`/`target` 的运行时改写（只作为写出属性保留）。
  2. 在 `html.rs` 实现解析与白名单检查。
  3. 在 `html.rs` 实现写出与转义。
  4. 写入夹具。
- **代码草图**　`legacy-tiptap-marks.md` 的完整内容（以换行结尾）：

  ```markdown
  # 旧版富文本样本

  <p style="text-align: center">居中段落</p>

  <p>这是<u>下划线</u>、<mark>高亮</mark>、x<sup>2</sup> 与 H<sub>2</sub>O。</p>

  <ul data-type="taskList"><li data-checked="true" data-type="taskItem"><label><input type="checkbox" checked="checked"><span></span></label><div><p><u>已完成</u></p></div></li><li data-checked="false" data-type="taskItem"><label><input type="checkbox"><span></span></label><div><p>未完成</p></div></li></ul>

  <div class="note">保持原样的 HTML</div>

  普通 Markdown 段落。
  ```
- **注意事项与陷阱**
  - `html5ever 0.27` 的 `parse_fragment` 是四参数版本（以 `~/.cargo/registry/src/*/html5ever-0.27.0/src/driver.rs` 为准）；`.one()` 需要导入 `html5ever::tendril::TendrilSink`。
  - 片段解析会补全缺失的结束标签，因此白名单检查要在解析后的树上做，而不是对原文做正则匹配。
  - 白名单外的任何标签或属性（如 `class`、`style` 中的其他声明、`script`）都让整块保持原样，绝不丢弃未知内容。
  - 写出的 HTML 只用于改动过的块；属性顺序与 Tiptap 的 `min-width` 样式等细节不要求逐字节一致，但 `master` 的 `parseMarkdownContent` 必须能读回（元素与属性名相同即可）。
- **日志与 i18n**　无日志：纯函数，结构降级由任务 2 的 `opaque_blocks` 计数体现。无 i18n。
- **测试**（`html.rs` 的 `mod tests`）
  - `legacy_paragraph_html_is_editable`：夹具第 3 块解析为段落，标记依次为 `Underline`、`Highlight`、`Superscript`、`Subscript`。
  - `centered_paragraph_keeps_alignment`：第 2 块 `align == Some(Center)`。
  - `legacy_task_list_html_is_editable`：第 4 块为两项任务列表，勾选状态为 `true`、`false`。
  - `unknown_tags_or_attributes_stay_opaque`：`<div class="note">`、`<p style="color: red">`、`<p><script>x</script></p>` 都返回 `None`。
  - `html_block_writes_single_line_with_escaped_newlines`：含硬换行与代码块的内容写出后不含 `\n`，含 `&#10;`。
  - `written_html_reparses_to_same_content`：第 2–4 块写出后再经 `parse_legacy_block` 读回，内容相等。
  - `text_and_attributes_are_escaped`：文本 `a<b&c` 与链接 `x"y` 的转义结果精确相等。
- **完成条件**　`cargo test -p rich-text --lib html::tests` 报告 7 passed；`cargo build -p rich-text` 成功。

### 任务 5　编辑操作

- **目的**　把键盘、输入法、粘贴等意图转换为可逆事务，并提供光标移动与选区计算。它不依赖 GPUI，让编辑语义可以完全用单元测试锁定。
- **前置**　任务 2 的数据类型方法与 `parse_document`（测试用）。
- **文件**　修改 `library/rich-text/src/editing.rs`：实现任务 1 的签名，末尾加 `#[cfg(test)] mod tests`。
- **接口**　实现任务 1 的签名：
  - `plan(document, selection, stored_marks, operation)`：校验选区（失效返回 `InvalidEdit`），克隆受影响的顶层块并修改，返回事务；`at` 为首个受影响块的下标，`removed` 为原块，`inserted` 为新块（修改的块用 `with_content` 保留身份，新建的块用 `Block::new`，间隔为两个换行），`selection_after` 为操作后的光标。不修改 `document`。
  - `apply(document, transaction, forward)`：`forward` 时检查 `document.blocks[at..]` 的 ID 与 `removed` 一致后替换为 `inserted`；反向时检查与 `inserted` 一致后替换回 `removed`。ID 不一致返回 `InvalidEdit`。
  - `move_position(document, position, direction, granularity)`：`Grapheme` 按 `unicode_segmentation` 的字素簇移动，`Word` 按 `split_word_bound_indices` 跳过空白后移动一个词，`Leaf` 移到当前叶子首或尾，`Document` 移到文档首或尾；到达叶子边界时进入相邻叶子（跳过没有叶子的块）。
  - `word_selection(document, position)`：选中光标所在的词（双击）。
  - `selection_ranges(document, selection)`：按叶子列出被选中的字节范围，供视图画选区。
  - `selected_text(document, selection)`：选中的纯文本；同一块内的叶子之间用 `\n`，块之间用 `\n\n`，图片的 `U+FFFC` 去掉。
- **步骤**
  1. 阅读 `master:packages/ext/md/src/index.vue` 的 `formatTools`、`listTools`、`blockTools`、`scriptTools`、`alignmentTools`、`setTextStyle`，以及 `master:packages/nodes/textNode/src/markdownEditor.vue` 的 `run`。保留：标题 1–6 与正文切换、三种列表、引用、代码块、六种行内标记、上下标互斥、四种对齐。丢弃：Tiptap 命令链。
  2. 在 `editing.rs` 实现各操作，语义如下（“选区”指非折叠选区，先按“删除选区”处理再执行后续动作，整体仍是一个事务）：

     | 操作 | 语义 |
     |---|---|
     | `InsertText(t)` | 剔除 `U+FFFC`；在代码块内原样插入；在其他叶子中每个 `\n` 等价于一次 `SplitBlock`。插入文本的标记：`stored_marks` 为 `Some` 时用它，否则用 `marks_at(光标)` |
     | 删除选区 | 同一叶子内删除范围；跨叶子时保留起点叶子前段与终点叶子后段并合并为起点叶子，删除其间全部叶子与块；起点与终点在同一表格的不同单元格时，按矩形单元格选区清空涉及的单元格文本，不合并 |
     | `Delete(方向, 粒度)` | 折叠选区时按 `move_position` 得到范围后删除；位于叶子开头的向后删除：叶子号大于 0 且当前块不是表格时，把当前叶子并入同一块的前一个叶子末尾（列表项第二段、引用子段据此合并）；列表项首段开头先把该项提升为段落；前一块是原样块或分隔线时删除该块；前一块有叶子且不是表格时把当前叶子并入前一个叶子末尾；前一块是表格时只把光标移到最后一个单元格末尾（不产生事务，返回 `InvalidEdit`，会话据此改为移动光标）。表格内的向后删除只移动光标：叶子开头移到前一个叶子末尾，首叶时移到前一块最后一个叶子末尾。位于叶子末尾的向前删除同理：同一块内并入下一个叶子；表格内只移动光标到下一个叶子开头，末叶时移到下一块第一个叶子开头 |
     | `SplitBlock` | 段落与标题在光标处拆成两块（标题后半段成为段落）；列表项拆成两项，空项再按一次变回列表后的段落；代码块内插入 `\n`；表格单元格内在单元格中新增段落 |
     | `InsertHardBreak` | 插入 `\n`（代码块外即硬换行） |
     | `ToggleMark(m)` | 选区内全部已有 `m` 时移除，否则添加；`Link` 返回 `InvalidEdit`（链接编辑待宿主接口）；折叠选区返回 `InvalidEdit`（由会话改为切换 `stored_marks`） |
     | `SetBlockType` | 把光标所在顶层段落、标题或代码块改为目标类型，保留文本；代码块转出时丢弃标记 |
     | `ToggleQuote`、`ToggleList(t)` | 选区覆盖的连续顶层块包进或移出引用、列表；`Task` 列表的项 `checked = Some(false)` |
     | `SetAlign(a)` | 设置选区涉及叶子的 `align`；`Some(Left)` 视同 `None` |
     | `ToggleTask { block, leaf }` | 把包含该叶子的列表项 `checked` 取反；该项不是任务项返回 `InvalidEdit` |
     | `InsertFragment(blocks)` | 只有一个段落时按行内插入（保留其标记与图片）；否则在光标处拆分当前块，把片段作为新块插入其间；光标在代码块内时只插入片段的纯文本 |
     | `ReplaceRange { .. }` | 把指定叶子的字节范围替换为文本，标记取范围起点的 `marks_at` |
  3. 在 `editing.rs` 实现移动、选区范围与选中文本。
- **注意事项与陷阱**
  - 所有偏移是 UTF-8 字节偏移，必须落在字符边界；字素簇移动不能把 emoji 修饰符或组合符拆开。
  - 合并、拆分后叶子号会变化；`selection_after` 必须按新块内容重新计算叶子号。
  - 计划函数不得修改文档；所有失败都在克隆上发生，返回错误时文档与选区不变。
  - 新建块的间隔用两个换行（`LineEnding::CrLf` 时为 `\r\n\r\n`）。
- **日志与 i18n**　无日志：纯函数，事务提交的日志在任务 6。无 i18n。
- **测试**（`editing.rs` 的 `mod tests`，用 `parse_document` 构造内联文档）
  - `typing_inherits_marks_except_link_and_code_end`、`stored_marks_apply_to_inserted_text`
  - `backspace_deletes_whole_grapheme_cluster`（家庭 emoji 与组合音标）
  - `enter_splits_paragraph_heading_and_list_item`、`enter_in_empty_list_item_lifts_to_paragraph`、`enter_in_code_block_inserts_newline`
  - `backspace_at_block_start_merges_with_previous_text_block`、`backspace_after_opaque_block_removes_it`
  - `cross_block_selection_delete_merges_endpoints`
  - `toggle_mark_on_selection`、`superscript_and_subscript_are_exclusive`
  - `set_heading_and_toggle_lists_and_quote`、`toggle_task_flips_checked`
  - `insert_fragment_inline_and_multi_block`
  - `transaction_apply_and_reverse_restore_blocks`、`apply_rejects_mismatched_block_ids`
  - `edited_block_keeps_id_gap_source_and_baseline`
  - `word_and_grapheme_movement_cross_leaves`、`selected_text_joins_leaves_and_blocks`
- **完成条件**　`cargo test -p rich-text --lib editing::tests` 报告 25 passed；`cargo build -p rich-text` 成功。

### 任务 6　编辑会话：撤销重做与 `edited_source`

- **目的**　把事务组织成撤销栈、维护序列化结果和“是否已编辑”，并实现组合态只改显示、提交才成为一步撤销。规格的 `Changed` 与 `edited_source` 语义在这里落实。
- **前置**　任务 3 的 `serialize`；任务 5 的 `plan`、`apply`；任务 1 的 `EditSession` 声明。
- **文件**　修改 `library/rich-text/src/session.rs`：实现任务 1 的签名，末尾加 `#[cfg(test)] mod tests`。
- **接口**　实现任务 1 的签名：
  - `new(document)`：调用 `ensure_editable_leaf`，选区为 `first_position()` 处的光标，`history = UndoHistory::new().max_undos(100)`，`serialized = serialize(&document)?`，`edited = serialized != document.original`。
  - `edit(operation)`：只读返回 `ReadOnly`；组合进行中先 `commit_composition(None)`；`ToggleMark` 且选区折叠时切换 `stored_marks` 并返回 `Selection`；其他操作 `plan` 后进入 `commit`（见步骤 2）。`Delete` 计划返回 `InvalidEdit` 而光标在叶子开头、前一块为表格时，改为把光标移到表格最后一个单元格末尾并返回 `Selection`。
  - `apply_planned(transaction)`：只读返回 `ReadOnly`；先丢弃进行中的组合（不提交预编辑文本）；否则进入 `commit`，不参与输入合并。
  - `undo` / `redo`：先丢弃进行中的组合；取出 `UndoHistory::undo` 或 `redo` 返回的事务组，依次反向或正向 `apply`；选区设为最早事务的 `selection_before`（撤销）或最后事务的 `selection_after`（重做）；重算序列化；返回 `Content`。无可撤销项返回 `Unchanged`（丢弃过组合时返回该组合所在块的 `Display`）。只读返回 `ReadOnly`。
  - `set_selection`：选区不同则清空 `stored_marks` 与 `typing_end`，返回 `Selection`；组合进行中先提交组合。
  - `set_read_only(true)`：取消组合；返回 `Selection`（视图据此重绘）。
  - `compose(text, selected)`：只读返回 `ReadOnly`；`text` 为空等同 `cancel_composition`。没有组合时：选区跨叶子时只把选区折叠到起点（不删除文本），`replaced` 为空范围；同一叶子内的选区把 `replaced` 设为选中的范围。已有组合时只替换 `text` 与 `selected`。不修改文档，返回 `Display(block)`。
  - `commit_composition(text)`：没有组合返回 `Unchanged`；用 `text`（`None` 时用当前组合文本）规划一次 `ReplaceRange { range: replaced }`，作为独立的撤销步骤提交（结果为空操作时按 `commit` 规则不写历史）；文本与 `replaced` 都为空时只清除组合并返回 `Display`。
  - `cancel_composition()`：清除组合，返回 `Display(block)`；没有组合时返回 `Unchanged`。
  - `display_leaf(block, leaf)`：组合所在叶子返回把 `replaced` 替换为组合文本、并在该范围加 `Underline` 标记的副本；其他返回借用。
  - `edited_source()`：`edited` 为真时返回 `Some(&serialized)`，否则 `None`。
- **步骤**
  1. 阅读 `master:packages/ext/md/src/index.vue` 的 `onUpdate`（写回时沿用原文换行）、`master:apps/web/src/pages/workspace/panels/document/documentSession.ts` 的 `updateText`（文本与当前相同时不标脏）。保留：只有实际变化才算已编辑；撤回到原文时不算已编辑。丢弃：保存、修订号与 Vue 状态（属于 `app`）。
  2. 在 `session.rs` 实现私有 `commit(transaction, coalesce: bool) -> Result<SessionChange, EditError>`：事务的 `removed` 与 `inserted` 在 `content` 和 `gap_before` 上完全一致时视为空操作——不应用、不写历史、不重算序列化、不改 `edited`，只在选区实际变化时更新选区并返回 `Selection`，否则返回 `Unchanged`；否则 `apply` 前向事务；`serialize` 失败时反向 `apply` 并返回该错误（文档与选区不变）；成功后 `coalesce` 为真时用 `start_grouping`/`push`/`end_grouping` 并入上一组，否则直接 `push`；更新选区、`serialized`、`edited`；返回 `Content(vec![Splice { at, removed, inserted }])`。
  3. 在 `session.rs` 实现输入合并：`InsertText` 的文本是单个字素簇、且光标等于 `typing_end`、且选区折叠时 `coalesce = true`；提交后 `typing_end` 设为新光标；其他操作、撤销、重做、组合提交、`set_selection` 到别处都清空 `typing_end`。
  4. 在 `session.rs` 实现组合与只读。
- **注意事项与陷阱**
  - `UndoHistory` 来自 `gpui_kit::base::UndoHistory`，是纯数据结构，不需要 `App`；不要设置 `group_interval`，合并完全由步骤 3 的确定性规则决定。
  - 撤销后块的 `content` 回到 baseline，`is_pristine` 自动为真，因此“撤回至原内容”时 `edited` 为假；不需要额外记录“是否原始”。
  - 组合期间 `edited_source` 只反映已提交的内容；组合不进入撤销栈。
  - `undo` 返回的事务组是“最新在前”，逐个反向应用；`redo` 是“最早在前”。
- **日志与 i18n**
  - 每次提交：`tracing::trace!(operation, blocks_removed, blocks_inserted, "rich text edit applied")`，`operation` 为固定小写类别（`insert_text`、`delete`、`split_block`、`toggle_mark`、`replace_range`、`fragment`、`planned` 等）。撤销重做：`tracing::trace!(transactions, "rich text undo")`、`"rich text redo"`。组合：`tracing::trace!(phase, utf8_len, "rich text composition")`，`phase` 为 `start`、`update`、`cancel`、`commit`。
  - 提交后序列化失败并回滚：`tracing::warn!(error = %error, "rich text edit rolled back")`，在此处记录一次。
  - 无 i18n：错误变体沿用任务 1。
- **测试**（`session.rs` 的 `mod tests`）
  - `undo_back_to_original_clears_edited_source`、`retyping_original_text_clears_edited_source`
  - `consecutive_typing_coalesces_into_one_undo_step`、`caret_move_breaks_typing_group`、`redo_is_cleared_by_new_edit`、`history_keeps_one_hundred_steps`
  - `composition_updates_display_only`（`edited_source` 为 `None`，`display_leaf` 含组合文本）
  - `composition_commit_is_one_undo_step`、`composition_cancel_leaves_document_untouched`、`composition_over_selection_restores_on_cancel`
  - `read_only_rejects_edits_but_allows_selection`
  - `failed_serialization_rolls_back`：用 `apply_planned` 提交一个插入 `TableGrid` 的事务，该表格两个单元格的跨度占用同一格位（布局无效）；`write_table_html` 在任务 11 前是返回错误的桩，任务 11 后因 `table_map` 校验失败同样返回错误。断言返回 `UnsupportedStructure`，且文档块、选区、`edited_source` 与提交前相同。
  - `backspace_into_table_moves_caret`
- **完成条件**　`cargo test -p rich-text --lib session::tests` 报告 17 passed；`cargo build -p rich-text` 成功。

### 任务 7　GPUI 编辑视图

- **目的**　把会话呈现为可聚焦、可选择、可键盘编辑的 GPUI 实体，实现规格的公共契约。渲染复用 Kit 的 `editor_host`，不自绘文字排版。
- **前置**　任务 6 的 `EditSession`；任务 5 的移动与选区函数；theme 施工单中提供正文、选区令牌的任务（`AppTheme`、`ThemeRegistry`、`ThemePreference`）。
- **文件**
  - 修改 `library/rich-text/src/editor.rs`：替换任务 1 的桩为完整实现（只调用 `table_view::render_table` 与 `table` 模块的桩，不修改这两个文件）。
  - 创建 `library/rich-text/tests/editor.rs`：集成测试。
- **接口**　实现规格契约（签名见任务 1）。`RichTextEditor` 的私有字段与 crate 内部方法：

  ```rust
  pub struct RichTextEditor {
      session: EditSession,
      focus_handle: FocusHandle,
      list_state: ListState,
      rendered: Rc<Vec<RenderedBlock>>,
      geometry: HashMap<u64, LeafGeometry>,
      dragging: bool,
      search: Option<(SearchQuery, Vec<SearchMatch>, usize)>,
      images: HashMap<String, Arc<Image>>,
      requested_images: HashSet<String>,
      _subscriptions: Vec<Subscription>,
  }

  pub(crate) enum RenderedBlock {
      Kit { id: BlockId, node: BlockNode, flow: FlowPosition },
      Table { id: BlockId, grid: TableGrid },
      TaskList { id: BlockId, list: List },
  }

  impl RichTextEditor {
      pub(crate) fn session(&self) -> &EditSession;
      pub(crate) fn session_mut(&mut self) -> &mut EditSession;
      pub(crate) fn leaf_geometry(&self, key: u64) -> Option<&LeafGeometry>;
      pub(crate) fn after_change(&mut self, change: SessionChange, window: &mut Window, cx: &mut Context<Self>);
  }
  ```

  `after_change`：`Content` 时按每个 `Splice` 重建对应的 `RenderedBlock` 并 `list_state.splice(at..at + removed, inserted)`，发出 `EditorEvent::Changed`，调用 `window.notify_text_input_changed(&focus_handle)`；`Display(block)` 时只重建该块；`Selection` 时调用 `window.notify_text_selection_changed(&focus_handle)`；除 `Unchanged` 外都 `cx.notify()` 并把光标所在块滚入视野（`list_state.scroll_to_reveal_item`）。任务 8、10、11 通过它提交变化。

  `execute` 把公共命令映射到 `EditOperation` 或会话动作：`ToggleMark`、`SetBlockType`、`ToggleQuote`、`ToggleList`、`SetAlignment`、`ToggleTask`、`Undo`、`Redo`、`InsertText`、`InsertMarkdown`、`InsertImage`、`InsertTable`、`Table`。`ToggleTask` 检查光标所在任务列表项；`InsertMarkdown` 用 `parse_fragment` 解析后按 `InsertFragment` 插入；`InsertImage` 插入 `U+FFFC` 与 `Atom`；`InsertTable` 生成 `rows × columns` 的 GFM 表格，`rows` 含表头行；`Table` 调用 `table::plan_table_operation`。`find` 用 `search::find` 重算匹配并选中下一个（`forward` 决定方向），`replace_current` 替换当前匹配，`replace_all` 用 `search::plan_replace` 提交一个事务。`has_opaque_blocks` 委托 `document.has_legacy_table()` 或任一 `BlockContent::Opaque`。`provide_image` 存入 `images` 并 `cx.notify()`。
- **步骤**
  1. 阅读 `master:packages/ext/md/src/index.vue` 的 `editorOptions`（`aria` 属性、`handleClick`）、`handleShortcut`、`setMode`，`master:packages/nodes/textNode/src/markdownEditor.vue` 的 `rebuild`、`locked`、`copyText`，以及 `master:packages/nodes/textNode/src/markdownPreview.vue`。保留：只读时可选择与复制、切换模式不改原文、多行文本框角色。丢弃：Vue 组件、模式工具栏与提示文案（属于 `ui`）、`master` 的 50,000 字符或 1,000 行默认原文规则（由 `ui` 决定何时调用 `open`）。
  2. 在 `editor.rs` 实现 `open`：`parse_document(source)?`；`has_legacy_table()` 为真时返回 `UnsupportedStructure`；`EditSession::new`；`cx.new` 创建实体：`focus_handle = cx.focus_handle()`，`ListState::new(块数, ListAlignment::Top, px(800.))`，构建 `rendered`，订阅 `cx.observe_global::<AppTheme>(|this, cx| { 重建全部 rendered; cx.notify() })`。
  3. 在 `editor.rs` 实现块到 Kit 节点的映射（`gpui_kit::base::text::editor_host`）：叶子用 `session.display_leaf` 取文本，构造 `Paragraph::default()` 并 `push(InlineNode::new(文本).marks(标记))`，图片位置先 `let mut image = ImageNode::default();`，再分别赋 `image.url`、`image.alt = Some(..)`、`image.title = Some(..)`（`ImageNode` 有私有字段，不能用结构体字面量构造），然后 `push(InlineNode::image(image))`，最后 `.with_leaf_key(leaf_key(id, 叶子号))`；`TextMark` 是带 bool 字段的结构体：从 `TextMark::default()` 出发，`Bold`、`Italic`、`Strike`、`Underline`、`Code`、`Highlight`、`Link` 依次调用 `bold()`、`italic()`、`strikethrough()`、`underline()`、`code()`、`highlight(colors.accent.subtle)`、`link(..)`；`Superscript`、`Subscript` 不加视觉标记（见待定问题）。标题用 `BlockNode::Heading`，代码块用 `CodeBlock::from_code(..).with_leaf_key(..)`，引用和列表用对应 `BlockNode` 变体，`needs_html` 为假的表格用 `Table::new(rows, aligns)`，为真的表格生成 `RenderedBlock::Table`，原样块用 `editor_host::parse_markdown(raw, Arc::default())` 的结果包进 `BlockNode::Root`（不带叶子键，因而只读）；它返回 `Result<Vec<BlockNode>, SharedString>`，`Err` 时把 `raw` 当作一段纯文本 `Paragraph` 显示，并记 `tracing::debug!(reason = "opaque_render_failed", ...)`，不 `unwrap`。`FlowPosition::at` 在重建时计算并存入 `RenderedBlock::Kit`。
  4. 在 `editor.rs` 构建每帧的 `RenderContext`：从 `cx.try_global::<AppTheme>()` 取主题；没有时用 `ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)`。`TextViewStyle::from_theme(&gpui_kit::base::Theme::global(cx))` 之后依次 `with_foreground(colors.text.primary)`、`with_muted_foreground(colors.text.muted)`、`with_link(colors.accent.text)`、`with_selection(colors.state.selected)`、`with_code_background(colors.surface.sunken)`、`with_border(colors.border.default)`、`with_dark(match theme.mode { ResolvedMode::Light => false, ResolvedMode::Dark => true })`；`RenderContext::new(style).with_body_font_size(theme.style.font.size_md)`；必须同时设置 `with_image_source`（每个地址都返回 `ImageSource::Custom(Arc::new(|_, _| None))`，即占位、不加载）和 `on_link_click`（本任务为空处理，任务 10 补全），否则 Kit 会自行加载远程图片或调用 `App::open_url`。
  5. 在 `editor.rs` 实现 `Render`：外层 `div().id("rich-text-editor").key_context("RichTextEditor").track_focus(&self.focus_handle).role(Role::MultilineTextInput).aria_label("Rich text editor").size_full()`，挂 `on_key_down`、`on_mouse_down`、`on_mouse_move`、`on_mouse_up`，链末调用 `.test_support()` 以注册测试观察；子元素为 `EditorElement`（见代码草图），其内容为 `list(list_state, 渲染闭包).size_full()`（列表必须铺满编辑器，否则首帧高度为零、文字不绘制）。渲染闭包捕获 `Rc<Vec<RenderedBlock>>`、`RenderContext` 与 `AppTheme` 的克隆：`Kit` 调用 `node.render_with_id(("rich-text-block", id.0), flow, &render_context, window, cx)`，`Table` 调用 `table_view::render_table`。
  6. 在 `editor.rs` 实现 `EditorElement`：`prepaint` 中用 `editing::selection_ranges` 与 `table::cell_selection` 计算装饰（颜色 `colors.state.selected`），在 `collect_leaf_geometry(装饰, || 内容.prepaint(window, cx))` 中预绘内容并把几何写回实体；`paint` 中先画内容，再在聚焦、非只读且选区头的叶子有几何时画宽 `px(2.)`、高 `caret_height()`、颜色 `colors.text.primary` 的光标，最后 `window.handle_input(&focus_handle, ElementInputHandler::new(bounds, editor.clone()), cx)`。
  7. 在 `editor.rs` 实现鼠标：按下时聚焦，找出包含该点的叶子几何（没有时取纵向最近者），`caret_for_position` 得到偏移；单击设光标、Shift 单击扩展、双击 `word_selection`、三击选整叶子；按住移动时扩展选区头；松开结束拖动。
  8. 在 `editor.rs` 实现 `on_key_down`。`Mod` 在 macOS 为 Cmd，其余平台为 Ctrl（用 `Modifiers::secondary(cx)` 判断）。组合进行中（`session.composition().is_some()`）不处理任何键，也不阻止传播。只在下表命中时调用 `cx.stop_propagation()`；其余键（含可打印字符）不处理、不阻止传播，交给输入处理器。快捷键沿用 `master` 所用 Tiptap 扩展的默认键位：

     | 按键 | 动作 |
     |---|---|
     | ←/→，Shift 扩展 | 字素移动；macOS Alt、其他平台 Ctrl 为按词；macOS Cmd 为行首行尾（用几何计算） |
     | ↑/↓，Shift 扩展 | 按当前光标横坐标在上下一行的几何中取位置；没有几何时退到相邻叶子首尾 |
     | Home/End；macOS Cmd+↑/↓，其他 Ctrl+Home/End | 行首行尾；文档首尾 |
     | Backspace/Delete；Alt（macOS）或 Ctrl 加删除 | `Delete(方向, Grapheme)`；按词 |
     | Enter；Shift+Enter 或 Mod+Enter | `SplitBlock`；`InsertHardBreak` |
     | Tab/Shift+Tab | `table::tab_target`；`None` 时不处理（焦点可移出） |
     | Mod+A、Mod+C、Mod+X | 全选；复制 `selected_text` 到剪贴板（只读也可）；剪切（只读时只复制） |
     | Mod+Z；Mod+Shift+Z 或 Mod+Y | 撤销；重做 |
     | Mod+B、Mod+I、Mod+U、Mod+Shift+S、Mod+E、Mod+Shift+H、Mod+.、Mod+, | 粗体、斜体、下划线、删除线、行内代码、高亮、上标、下标 |
     | Mod+Alt+0、Mod+Alt+1–6、Mod+Alt+C | 正文、标题 1–6、代码块 |
     | Mod+Shift+7、Mod+Shift+8、Mod+Shift+9、Mod+Shift+B | 有序、无序、任务列表；引用 |
     | Mod+Shift+L、E、R、J | 左、中、右、两端对齐 |

     修改类按键在只读时直接返回（不报错、不发事件）。`edit` 返回错误时保留缓冲与选区，记录日志，不发事件。
  9. 在 `editor.rs` 实现 `edited_source`（委托会话）与 `set_read_only`（委托会话后 `after_change`）。
  10. 编写 `tests/editor.rs`。
- **代码草图**

  ```rust
  struct EditorElement {
      editor: Entity<RichTextEditor>,
      content: Option<AnyElement>,
  }

  impl Element for EditorElement {
      type RequestLayoutState = AnyElement;
      type PrepaintState = ();
      fn id(&self) -> Option<ElementId>;
      fn source_location(&self) -> Option<&'static std::panic::Location<'static>>;
      fn request_layout(&mut self, id: Option<&GlobalElementId>, inspector_id: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, AnyElement);
      fn prepaint(&mut self, id: Option<&GlobalElementId>, inspector_id: Option<&InspectorElementId>, bounds: Bounds<Pixels>, request_layout: &mut AnyElement, window: &mut Window, cx: &mut App);
      fn paint(&mut self, id: Option<&GlobalElementId>, inspector_id: Option<&InspectorElementId>, bounds: Bounds<Pixels>, request_layout: &mut AnyElement, prepaint: &mut (), window: &mut Window, cx: &mut App);
  }
  ```

  集成测试的挂载方式（每个测试文件各自写一份，不抽公共模块）：

  ```rust
  extern crate gpui_kit as gpui;

  struct Host {
      editor: Entity<RichTextEditor>,
  }

  impl Render for Host {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
          self.editor.clone()
      }
  }

  fn mount<'a>(cx: &'a mut TestAppContext, source: &str) -> (Entity<Host>, &'a mut VisualTestContext) {
      cx.update(|cx| {
          gpui_kit::init(cx);
          theme::install(ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None), cx);
      });
      cx.add_window_view(|window, cx| Host {
          editor: RichTextEditor::open(source, window, cx).expect("fixture opens"),
      })
  }
  ```
- **注意事项与陷阱**
  - GPUI 对所有实现 `Element` 的类型自动提供 `IntoElement`；不要再为 `EditorElement` 手写 `impl IntoElement`，否则会与通用实现冲突（E0119）。
  - `Element::prepaint` 返回 `Self::PrepaintState`，`request_layout` 的状态类型也必须是布局后的子元素；`AnyElement` 不实现 `Clone`，`EditorElement` 用 `Option::take` 取内容，并在 `request_layout` 返回它、`prepaint`/`paint` 继续使用同一份。
  - `window.find` 来自 `gpui_kit::test::TestWindowExt`，只观察链末调用 `.test_support()` 的元素；没有 `.test_support()` 时注册路径为 `<none>`。
  - `EditorElement::prepaint` 中更新实体（写回几何）时，编辑器实体并不处于 `update` 中，这是安全的；不要在 `Render::render` 内对自身调用 `update`。
  - `collect_leaf_geometry` 只返回本帧预绘过的叶子；虚拟列表外的叶子没有几何，光标、上下移动与输入法边界都要处理“没有几何”的情形。
  - 叶子装饰的范围以叶子文本字节计，图片按一个 `U+FFFC` 计（与本包叶子文本一致）。
  - 可打印字符与输入法文本经 `EntityInputHandler` 到达（任务 8）；`on_key_down` 若对它们 `stop_propagation`，输入会丢失。
  - 若 `ui` 的全局快捷键与上表冲突，以 `ui` 为准；编辑器只处理到达它的按键。
  - 测试文件里不要 `use gpui_kit::*`（会遮蔽 `#[test]`），显式导入类型；`#[gpui_kit::test]` 的展开需要 `extern crate gpui_kit as gpui;`。
  - 头部测试窗口有文本布局；若某平台的测试文本系统不产生几何，点击类测试改用 `window.find(("rich-text-block", 块号))` 的边界计算坐标，不要放宽断言。
- **日志与 i18n**
  - `open` 成功：`tracing::debug!(blocks, bytes, duration_ms, "rich text editor opened")`；拒绝：`tracing::debug!(reason = "legacy_table", "rich text open refused")`（错误交给宿主处理与记录，不在此记 `warn`）。
  - 编辑失败：`tracing::debug!(error = %error, "rich text edit failed")`，在键盘处理处记录一次。
  - 无 i18n：控件不显示文字；根元素的无障碍标签为英文 `Rich text editor`。`open` 的错误按任务 1 的键由 `ui` 显示。
- **测试**（`tests/editor.rs`，`#[gpui_kit::test]`）
  - `opening_without_edits_reports_no_edited_source`：四份夹具（`readme-mixed-html.md` 与 `complex-html-table.md` 都含 HTML 表格，在任务 11 前预期 `UnsupportedStructure`，测试按 `open` 结果分支：`Ok` 时断言 `edited_source() == None`，`Err` 时断言是 `UnsupportedStructure`）。
  - `open_refuses_unparseable_html_table`：`"<table><tr><td><table><tr><td>x</td></tr></table></td></tr></table>\n"` 返回 `UnsupportedStructure`（任务 11 后仍成立）。
  - `backspace_emits_changed_and_updates_edited_source`：订阅事件，点击段落末尾后按 Backspace，收到一次 `Changed`，`edited_source` 为去掉末字的全文。
  - `undo_to_original_emits_changed_and_clears_edited_source`
  - `shift_arrow_extends_selection_across_blocks`：从首段末尾 Shift+→ 两次后 Mod+C，剪贴板为跨块文本。
  - `read_only_keeps_selection_and_copy`、`typing_keys_are_ignored_in_read_only_mode`
  - `mod_b_toggles_bold_on_selection`
  - `find_and_replace_all_update_edited_source`：`find` 返回匹配数并选中第一个，`replace_all` 更新 `edited_source`。
  - `render_without_app_theme_uses_builtin_fallback`：不设置 `AppTheme` 时打开并渲染一帧不崩溃。
  - `editor_root_exposes_multiline_text_role`：`window.find("rich-text-editor").role() == Some(Role::MultilineTextInput)`。
- **完成条件**　`cargo test -p rich-text --test editor` 报告 12 passed；`cargo build -p rich-text` 成功，剩余警告只有 `dead_code`。

### 任务 8　输入法

- **目的**　通过 GPUI 的 `EntityInputHandler` 接入平台输入法：组合只改显示，提交成为一步撤销，候选窗定位在组合文本处。没有它，控件收不到任何文字输入。
- **前置**　任务 7 的 `RichTextEditor` 内部方法 `session`、`session_mut`、`leaf_geometry`、`after_change`；任务 6 的组合接口。
- **文件**
  - 修改 `library/rich-text/src/input.rs`：替换空实现。
  - 创建 `library/rich-text/tests/ime.rs`。
- **接口**　`impl EntityInputHandler for RichTextEditor`。输入法看到的“文档”是选区头所在叶子的显示文本（`display_leaf`，含组合），所有范围都是该文本的 UTF-16 下标：

  | 方法 | 行为 |
  |---|---|
  | `text_for_range` | 把 UTF-16 范围转换为 UTF-8（按字符边界收缩），返回子串，并写回实际范围到 `adjusted_range` |
  | `selected_text_range` | 组合中返回组合内的选区（`selected` 为 `None` 时为组合末尾）；否则选区两端在同一叶子时返回该范围及 `reversed`，跨叶子时返回选区头处的空范围 |
  | `marked_text_range` | 组合范围（`replaced.start` 起、组合文本长度）；没有组合时 `None` |
  | `unmark_text` | `commit_composition(None)` |
  | `replace_text_in_range(range, text)` | 组合中：`range` 为 `None` 或等于组合范围时 `commit_composition(Some(text))`；否则先取消组合再按普通替换处理。非组合：`text` 为 `"\n"` 时 `SplitBlock`；`range` 为 `Some` 时 `ReplaceRange`；为 `None` 时 `InsertText` |
  | `replace_and_mark_text_in_range(range, text, selected)` | 组合开始时若 `range` 为 `Some`，先把选区设为该范围；然后 `compose(text, selected 换算为 UTF-8)`；`text` 为空即取消 |
  | `bounds_for_range(range, element_bounds)` | 用叶子几何 `position_for_index` 求起点，宽取到范围终点（同一行时）或 `px(1.)`，高取 `line_height()`；没有几何返回 `None` |
  | `character_index_for_point(point)` | 几何 `index_for_position` 后换算为 UTF-16 |
  | `accepts_text_input` | `!session.read_only()` |
  | `text_length_utf16` | 当前叶子显示文本的 UTF-16 长度 |

  每个修改方法都把会话返回的 `SessionChange` 交给 `after_change`。错误（含 `ReadOnly`）不发事件，按日志规则记录。
- **步骤**
  1. 阅读 Kit 的参考实现与测试：`gpui-base-0.12.0/src/input/base/state.rs` 的 `replace_and_mark_text_in_range` 及其测试、`gpui-kit-0.12.0/tests/integration/input/composition.rs`、`gpui-kit-0.12.0/src/test/input.rs` 的 `TestInput`（源码位置：`~/.cargo/registry/src/*/` 下同名目录）。保留：空预编辑即取消、`unmark` 保留文本、UTF-16 范围语义、整次组合一步撤销。
  2. 在 `input.rs` 写 UTF-16 与 UTF-8 的换算函数（越界钳制到文本长度，落在代理对或多字节字符中间时向前对齐到字符边界）。
  3. 在 `input.rs` 实现上表各方法。
  4. 编写 `tests/ime.rs`，用 `gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, editor.clone()), window)` 驱动 `compose_text`、`commit_text`、`unmark_text`，用 `window.input` 输入普通文字。
- **注意事项与陷阱**
  - 组合期间文档不变：不要在 `replace_and_mark_text_in_range` 中调用 `edit`。
  - `ElementInputHandler` 在每帧 `paint` 安装一次（任务 7），只对聚焦的实体生效；测试先点击编辑区聚焦。
  - 测试桥只驱动协议，不驱动真实输入法、候选窗或平台事件转换；真实平台验收在任务 12。
  - 不要从 `EntityInputHandler` 方法里对编辑器实体调用 `update`（方法已在实体更新中执行），直接改 `self`。
- **日志与 i18n**　组合各阶段的 `trace` 由任务 6 记录；本任务只在换算失败时 `tracing::trace!(reason, "rich text input range adjusted")`。无 i18n：输入法不产生文案。
- **测试**（`tests/ime.rs`）
  - `composition_start_and_update_do_not_mark_edited`：`compose_text(None, "n", Some(1..1))`、`compose_text(None, "ni", Some(2..2))` 后 `edited_source() == None`，未收到 `Changed`，`marked_text_range` 正确。
  - `composition_cancel_restores_original`：`compose_text(None, "", None)` 后无 `Changed`，`edited_source() == None`。
  - `composition_commit_forms_one_undo_step`：`n`→`ni`→提交“你”后收到一次 `Changed`；Mod+Z 一次回到原文且 `edited_source() == None`。
  - `composition_ranges_use_utf16`：叶子含 `🦀` 时替换与标记范围按 UTF-16 计。
  - `composition_replacing_selected_text_restores_on_cancel`
  - `unmark_keeps_preedit_text`
  - `bounds_for_marked_range_returns_window_rect`：返回 `Some` 且位于编辑区边界内。
  - `text_input_is_refused_in_read_only_mode`：`accepts_text_input` 为假，`window.input("a")` 不改变内容。
  - `newline_commit_splits_block`
  - `plain_typing_inserts_text_and_coalesces_undo`：`window.input("abc")` 后一次 Mod+Z 撤回三个字符。
- **完成条件**　`cargo test -p rich-text --test ime` 报告 12 passed；`cargo build -p rich-text` 成功。

### 任务 9　查找替换引擎

- **目的**　提供不依赖 GPUI 的查找与替换计算，替换形成一个撤销步骤。宿主通过 `RichTextEditor::find`、`replace_current`、`replace_all` 使用它。
- **前置**　任务 5 的 `Transaction` 与 `plan`；任务 6 的 `EditSession::apply_planned`（测试 `replace_all_is_one_transaction`、`replace_in_read_only_session_fails` 调用它）；任务 2 的数据类型；任务 7 已写好 `editor.rs` 的公共查找方法。
- **文件**　修改 `library/rich-text/src/search.rs`：实现任务 1 的签名，末尾加 `#[cfg(test)] mod tests`。
- **接口**　实现任务 1 的签名：
  - `find(document, query)`：在每个叶子文本内查找（不跨叶子，不查原样块）；`case_sensitive` 为假时按字符的 Unicode 小写序列比较，返回的范围是原文的字节范围；空查询返回空；匹配不重叠，从左到右。
  - `plan_replace(document, selection, query, matches, replacement)`：先用 `find` 重新计算并确认 `matches` 中每一项仍存在，否则返回 `InvalidEdit`；按块合并为一个事务（每个受影响块一次 `with_content`），替换文本继承匹配起点的标记；`selection_after` 为最后一处替换的末尾。
- **步骤**
  1. 阅读 `master:packages/ext/md/src/index.vue` 的 `openSearch`、`searchStatus` 与查找面板模板。保留：默认不区分大小写、上一个/下一个、全部替换。丢弃：Tiptap `FindAndReplace` 扩展的存储形式与面板（属于 `ui`）。
  2. 在 `search.rs` 实现匹配：为叶子文本建立 `(原字节偏移, 小写字符)` 序列，对查询做同样的小写化，在字符序列上做子串匹配后映射回字节范围。
  3. 在 `search.rs` 实现替换规划。
  4. 不写 `dead_code` 抑制；公共方法已在任务 7 接线。
- **注意事项与陷阱**
  - 小写化可能改变字节长度（如 `İ`），不能先整体小写再按字节下标切片。
  - `U+FFFC` 不参与匹配，除非查询本身含有它（查询中的 `U+FFFC` 先剔除）。
  - 只读会话由 `EditSession::apply_planned` 拒绝；本模块不检查只读。
- **日志与 i18n**　`find` 结束时 `tracing::trace!(matches, duration_ms, "rich text search")`；绝不记录查询文本。无 i18n：查找面板文案属于 `ui`。
- **测试**（`search.rs` 的 `mod tests`）
  - `find_is_case_insensitive_by_default`、`find_respects_case_sensitive_flag`
  - `find_maps_offsets_through_case_folding`
  - `find_skips_opaque_blocks_and_image_atoms`
  - `replace_all_is_one_transaction`：经 `EditSession::apply_planned` 提交后一次撤销全部还原。
  - `replace_rejects_stale_matches`
  - `replace_in_read_only_session_fails`：`apply_planned` 返回 `ReadOnly`。
- **完成条件**　`cargo test -p rich-text --lib search::tests` 报告 7 passed；`cargo build -p rich-text 2>&1 | grep 'src/search.rs'` 无输出。

### 任务 10　链接、图片、任务列表与粘贴

- **目的**　把链接激活和图片请求交给宿主授权，让任务列表可点击切换，并支持粘贴 Markdown 文本。这些都是规格“行为与数据”验收项。
- **前置**　任务 7 的视图（`editor.rs`）；任务 5 的 `ToggleTask`、`InsertFragment`；任务 2 的 `parse_fragment`。
- **文件**
  - 修改 `library/rich-text/src/editor.rs`：在任务 7 的实现上增加本任务的行为。
  - 创建 `library/rich-text/tests/interaction.rs`。
- **接口**　不新增公共项。`editor.rs` 增加：
  - `RenderedBlock::TaskList { id: BlockId, list: List }` 变体：任务列表（任一项 `checked` 为 `Some`）由本模块自绘。
  - 私有字段 `images: HashMap<String, Arc<Image>>` 与 `requested_images: HashSet<String>`。
  - 根元素挂 `on_drop::<ExternalPaths>`：把光标放到落点，发出 `EditorEvent::PasteRequested { text: None, paths }`；粘贴键发出 `PasteRequested { text, paths }`，不在控件内直接插入，由宿主决定如何处理并调用 `execute(InsertMarkdown)`（代码块内用 `InsertText`）或 `provide_image` + `execute(InsertImage)`。
- **步骤**
  1. 阅读 `master:packages/ext/md/src/index.vue` 的 `editorProps.handleClick`、`handlePaste`、`pasteImages`、`queueImages`，`master:packages/ext/md/src/markdownContent.ts` 的 `loadMarkdownImage`、`resolveMarkdownPath`，以及 `master:packages/nodes/textNode/src/markdownPreview.vue` 的 `openLink`。保留：编辑态需 Ctrl/Cmd 点击才打开链接、预览（只读）态单击打开；`text/markdown` 或纯文本按 Markdown 解析后插入；代码块内粘贴纯文本；图片默认不加载、由宿主授权。丢弃：在控件内解析相对路径与读取文件（由宿主用 `text::resolve_relative_path` 与 `app` 完成）、图片落盘（`queueImages` 的写文件属于宿主）。
  2. 在 `editor.rs` 补全 `on_link_click`：只读或按住 `secondary` 修饰键时，经捕获的 `WeakEntity<RichTextEditor>` 发出 `EditorEvent::LinkActivated(href.to_string())`（`href` 为原文中的地址原值）；否则不做事，由鼠标处理放置光标。`WeakEntity::update` 的错误用 `if let Err(error)` 记录 `trace`，不丢弃。
  3. 在 `editor.rs` 的块重建中收集图片 `src`；`render` 中若出现未请求过的地址，加入 `requested_images` 并用 `cx.defer_in(window, ...)` 发出一次 `EditorEvent::ImageRequested(source)`（同一帧多张新图片各发一次）。`with_image_source` 先查 `images`，命中返回 `ImageSource::Image`，否则返回占位。
  4. 在 `editor.rs` 为任务列表自绘：每项一行，左侧 `div().id(("rich-text-task", (块号 << 20) | 项号)).role(Role::CheckBox).aria_toggled(Toggled::True/False)` 复选框（边框 `colors.border.default`，勾选时填充 `colors.accent.default`），点击时 `edit(ToggleTask { block, leaf: 该项首叶子 })` 并 `after_change`；只读时点击不切换；右侧为该项子块的 Kit 渲染（带叶子键）。
  5. 在 `editor.rs` 的按键表增加 Mod+V：只读时忽略；读取 `cx.read_from_clipboard()`，把文本与文件路径收集为 `PasteRequested { text, paths }` 并发出，不直接修改文档。根元素再挂 `on_drop::<ExternalPaths>`，把落点换算为光标位置后发出 `PasteRequested { text: None, paths }`。`on_drop` 不携带坐标，落点由同时注册的 `on_drag_move::<ExternalPaths>` 记录。宿主负责把文本按 Markdown 解析为块；控件没有插入块的公共命令，本任务的原样块提示（`parse_fragment`）暂不接线。
  6. 编写 `tests/interaction.rs`。
- **注意事项与陷阱**
  - `on_link_click` 与 `with_image_source` 的闭包要求 `Send + Sync`；`WeakEntity` 满足，`Rc` 不满足，不要捕获 `Rc`。
  - 在 `render` 中直接 `cx.emit` 会让宿主在渲染期间收到事件；用 `defer_in` 推迟到渲染之后。
  - 宿主在 `open` 返回后才订阅事件，因此不要在 `open` 内发 `ImageRequested`。
  - 粘贴中的原样块（如 HTML）作为新的原样块插入，保持只读，不要尝试解析为可编辑内容以外的形式。
- **日志与 i18n**
  - 链接：`tracing::debug!(kind, "rich text link activated")`，`kind` 为 `"external"`（`http`、`https`、`mailto`）、`"anchor"`（`#` 开头）或 `"relative"`；不记录地址。
  - 图片：`tracing::debug!(count, "rich text images requested")`。
  - 粘贴/拖入：`tracing::debug!(kind, bytes, paths, "rich text paste")`，`kind` 为 `"text"`、`"files"` 或 `"mixed"`；不记录文本或路径。
  - 无 i18n：复选框的无障碍标签为英文 `Task`；其余没有文案。
- **测试**（`tests/interaction.rs`；宿主在测试内订阅 `PasteRequested`，按事件调用 `execute(InsertMarkdown)`（代码块内 `InsertText`）或 `provide_image` + `execute(InsertImage)`）
  - `secondary_click_on_link_emits_link_activated`：文档 `"见 [说明](../docs/a.md)\n"`，按住 Mod 点击链接，收到 `LinkActivated("../docs/a.md")`。
  - `plain_click_on_link_places_caret`：不按修饰键点击后不发事件，随后输入字符插入在链接附近。
  - `read_only_click_on_link_emits_link_activated`
  - `images_render_as_placeholder_and_emit_image_requested_once`：只含图片段落的内联文档首帧后收到一次 `ImageRequested(src)`，再渲染不重复；调用 `provide_image` 后图片源可解析。
  - `task_checkbox_click_toggles_and_undoes`：点击 `- [ ] 任务` 的首个复选框后 `edited_source` 含 `- [x]`，Mod+Z 后为 `None`。大夹具的任务列表位于虚拟列表首屏之外，点击测试使用最小文档。
  - `paste_emits_paste_requested_and_host_inserts_blocks`、`paste_in_code_block_host_inserts_plain_text`、`paste_with_image_only_reports_paths`、`paste_is_ignored_in_read_only_mode`、`file_drop_emits_paste_requested_with_paths`
- **完成条件**　`cargo test -p rich-text --test interaction` 报告 10 passed；`cargo test -p rich-text --test editor` 仍全部通过；`cargo build -p rich-text` 成功。

### 任务 11　复杂表格

- **目的**　读写旧版含跨行、跨列、多段落单元格和非首行表头的 HTML 表格，并支持单元格选区、键盘导航、行列增删、合并拆分与撤销。完成前，打开含此类表格的文档返回 `UnsupportedStructure`，宿主沿用原文编辑器（规格待定问题的结论）。
- **前置**　任务 4 的 `parse_fragment_nodes`、`leaf_from_element`、`write_leaf_html`、`escape_attribute`；任务 6 的会话；任务 7 的视图与 `table_view::render_table` 调用点。
- **文件**
  - 修改 `library/rich-text/src/table.rs`：实现任务 1 的签名，末尾加 `#[cfg(test)] mod tests`。
  - 修改 `library/rich-text/src/table_view.rs`：实现 `render_table`。
  - 创建 `library/rich-text/tests/table.rs`。
- **接口**　实现任务 1 的签名：
  - `table_map(grid)`：按 HTML 表格布局规则把单元格放入 `width × height` 的格位（行优先，跳过被上方跨行占用的格位）；`slots[行 * width + 列]` 为占用该格位的 `(行号, 行内单元格号)`。格位重叠、行宽不一致或存在空格位时返回 `InvalidEdit`。
  - `parse_table_html(raw)`：片段必须恰好是一个 `table`，子树只允许 `colgroup`、`col`（`style`）、`thead`、`tbody`、`tr`、`th`、`td`；单元格只允许 `colspan`、`rowspan`、`colwidth`（逗号分隔整数）、`style`（只含 `text-align`），内容只能是若干 `p`（经 `leaf_from_element` 转换）或直接的行内内容（视为一个段落）；`table` 的 `style` 忽略。嵌套表格、其他标签或属性、`table_map` 失败都返回 `UnsupportedStructure`。`column_aligns` 取首行各列单元格的对齐。
  - `write_table_html(grid)`：先调用 `table_map`，失败时返回 `UnsupportedStructure`；否则写成单行 `<table style="min-width: {25 × 列数}px"><colgroup>{每列 <col style="min-width: 25px">，该列有宽度时为 <col style="width: {宽}px">}</colgroup><tbody>{行}</tbody></table>`；单元格 `<th|td colspan="c" rowspan="r"[ colwidth="w1,w2"][ style="text-align: x"]>`，内容为每个段落 `<p>` + `write_leaf_html` + `</p>`。
  - `cell_selection(document, selection)`：选区两端在同一表格的不同单元格时，返回覆盖两端单元格的最小矩形（扩展到包含所有被部分覆盖的跨行跨列单元格）内全部叶子号；否则 `None`。
  - `tab_target(document, selection, forward)`：光标在表格单元格内时返回下一个（或上一个）单元格首个叶子的 `Move`；在最后一个单元格按 Tab 时返回 `Plan(InsertRowAfter 的事务，光标移到新行首格)`；不在表格内返回 `None`。
  - `plan_table_operation(document, selection, operation)`：

    | 操作 | 语义（与 prosemirror-tables 一致） |
    |---|---|
    | `InsertRowBefore`/`After` | 在光标所在格位行前后插入一行；跨越插入边界的跨行单元格 `row_span + 1`，不新建该列单元格；新单元格的 `header` 取相邻行同列单元格 |
    | `DeleteRow` | 删除选区涉及的行；从该行开始的跨行单元格下移到下一行并 `row_span - 1`，从上方跨入的 `row_span - 1`；删光所有行等同 `DeleteTable` |
    | `InsertColumnBefore`/`After`、`DeleteColumn` | 列方向同理，调整 `col_span`、`col_widths` 与 `column_aligns` |
    | `MergeCells` | 需要 `cell_selection` 矩形且不部分覆盖任何跨格单元格，否则 `InvalidEdit`；合并为左上角单元格，跨度覆盖矩形，段落按行优先拼接（跳过空段落，至少保留一个） |
    | `SplitCell` | 光标所在单元格跨度大于 1 时拆为 1×1 单元格：原内容留在左上角，其余为一个空段落，`header` 沿用；否则 `InvalidEdit` |
    | `DeleteTable` | 用一个空段落块替换表格块 |

    结果经 `table_map` 校验后形成一个事务。
- **步骤**
  1. 阅读 `master:packages/ext/md/src/index.vue` 的 `tableTools`、`editTable`、`insertContent("table")`，以及 `master:packages/ext/md/src/markdownExtensions.ts` 的 `needsHtml`。保留：行列增删、删除表格、表格编辑后按 `needsHtml` 决定 GFM 或 HTML。新增（规格要求，`master` 工具栏未提供）：合并与拆分单元格。
  2. 在 `table.rs` 实现占位图、解析与写出。解析成功后，任务 2 的 `parse_document` 会把旧表格读为 `Table`，`has_legacy_table` 对可建模的表格不再为真，`open` 不再拒绝。
  3. 在 `table.rs` 实现单元格选区、Tab 与各操作；`TableOperation` 通过 `EditorCommand::Table` 由宿主调用，不需要 `dead_code` 抑制。
  4. 在 `table_view.rs` 实现 `render_table`：`div().id(("rich-text-table", 块号)).role(Role::Table).aria_row_count(高).aria_column_count(宽).grid().grid_cols(宽)`，按行优先输出每个单元格：`div().id(("rich-text-cell", 块号, 行, 单元格号)).role(表头 ? (行号为 0 ? Role::ColumnHeader : Role::RowHeader) : Role::Cell).aria_row_index(行).aria_column_index(列).col_span(c).row_span(r)`，边框 `colors.border.default`，表头背景 `colors.surface.sunken`，内容为每个段落叶子的 Kit `Paragraph`（带叶子键）渲染；`selected_leaves` 包含该格叶子时整格叠加 `colors.state.selected`。
  5. 编写 `table.rs` 单元测试与 `tests/table.rs`。
- **注意事项与陷阱**
  - CSS 网格的自动放置与 HTML 表格的格位规则一致（跳过已被跨行占用的格位），所以按源顺序输出单元格即可；不要手动计算 `col_start`。
  - 网格布局下没有“行”元素，读屏软件可能读不出行；任务 12 的人工验收若发现读不出行列位置，按 `issues/` 规则登记缺口。
  - 跨行单元格删除行时最容易出错：先用 `table_map` 定位，再改跨度，最后重新 `table_map` 校验。
  - 表格写回走 `markdown_writer::write_block`：`needs_html` 为假时仍写紧凑 GFM（例如普通 GFM 表格插入一行后），为真时写 HTML。
- **日志与 i18n**　表格操作：`tracing::trace!(operation, rows, columns, "rich text table edit")`；解析拒绝：`tracing::debug!(reason, "rich text table refused")`，`reason` 为 `"nested_table"`、`"unknown_markup"`、`"invalid_layout"`。无 i18n：表格菜单文案属于 `ui`；单元格无障碍信息用角色与行列号，不需要文案。
- **测试**
  - `table.rs` 单元测试：`legacy_table_parses_spans_headers_and_paragraphs`（夹具表格：3 列 4 行，`(1,0)` 跨两行，`(0,1)` 跨两列，`(1,1)` 有两个段落，第 4 行首格为表头）、`table_map_rejects_overlaps`、`nested_or_unknown_table_markup_is_rejected`、`insert_and_delete_rows_and_columns_respect_spans`、`merge_and_split_cells`、`merge_rejects_partial_span_cover`、`gfm_table_stays_compact_until_merge`、`written_table_reparses_to_same_grid`。
  - `tests/table.rs`：`opens_legacy_table_in_rich_mode`、`unedited_legacy_table_round_trips_bytes`（打开后 `edited_source() == None`）、`editing_cell_rewrites_only_table_block`（改一个单元格后，标题、段落和图片行与原文相同）、`written_table_reopens_with_same_structure`（把 `edited_source` 再 `open` 并比对网格）、`tab_moves_between_cells_and_adds_row_at_end`、`cell_selection_is_rectangular_across_spans`（拖选后复制，剪贴板含矩形内各格文本）、`table_edits_undo_and_redo`。
- **完成条件**　`cargo test -p rich-text --lib table::tests` 报告 8 passed，`cargo test -p rich-text --test table` 报告 8 passed；`cargo test -p rich-text --test editor` 中 `opening_without_edits_reports_no_edited_source` 对 `complex-html-table.md` 走 `Ok` 分支；`cargo build -p rich-text 2>&1 | grep -E 'src/table(_view)?\.rs'` 无输出。

### 任务 12　示例、人工验收与最终验收

- **目的**　提供真实窗口，人工验收中文拼音输入、候选窗、高 DPI、性能与读屏；汇总自动化结果。这些项目无法在头部测试中证明。
- **前置**　任务 8、9、10、11。
- **文件**
  - 创建 `library/rich-text/examples/editor.rs`：打开命令行参数给出的 Markdown 文件（`std::fs::read_to_string`，只读不写）；参数缺省或读取失败时用 `include_str!("../tests/fixtures/complex-html-table.md")`。窗口标题显示 `edited` 或 `unchanged`、只读状态与最近一次事件名；F5 切换只读。`open` 失败时标题显示 `unsupported structure`。
  - 创建 `library/rich-text/examples/large_document.rs`：生成不少于 100,000 个字符的文档（重复中英文混排段落、列表与代码块）、一张 1,000 行的 GFM 表格和一张 200 行含跨行跨列的旧 HTML 表格；窗口标题显示测量值。
- **接口**　无新增。示例只使用公共契约与 `theme` 公共接口。
- **步骤**
  1. 两个示例的 `main`：`gpui_kit::application().run(|cx| { gpui_kit::init(cx); theme::install(ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None), cx); 打开窗口 })`；`gpui_kit::open_window` 的错误用 `if let Err(error)` 记录 `tracing::error!` 后 `cx.quit()`，不用 `unwrap`。
  2. `large_document.rs` 测量：`open_ms`（`RichTextEditor::open` 耗时）；`first_frame_ms`（从启动到首个 `window.on_next_frame` 回调）；帧间隔：在每个 `on_next_frame` 回调中记录时间并重新注册，只统计小于 100 ms 的间隔，标题显示最近 2 秒的 p95；输入延迟：外层 `capture_key_down` 记录按键时间，下一帧回调计算差值，标题显示最近 20 次的 p95。标题每 500 ms 更新一次。不使用 `println!`。
  3. 按下列人工步骤验收，把结果写入本模块交付 PR 描述的“人工验收”表（列：平台与版本、输入法、显示缩放、步骤、结果、数值）。
- **人工验收步骤**

  | 编号 | 平台 | 步骤 | 记录 |
  |---|---|---|---|
  | M1 | macOS（系统简体拼音） | `cargo run -p rich-text --example editor`，在段落中输入 `zhongwen`，确认候选窗紧贴组合文本下方；选第一个候选；Mod+Z 一次撤回整个词；再次输入后按 Esc 取消，标题保持 `unchanged` | 候选窗与组合文本的垂直偏移（px）、撤销次数、取消后状态 |
  | M2 | Windows 11（微软拼音） | 同 M1 | 同 M1 |
  | M3 | Linux X11（IBus `libpinyin`；Fcitx5 `pinyin`，各一次） | 同 M1；Kit 依赖只启用 `x11`，在 X11 会话中测试 | 同 M1，分别记录两种框架 |
  | M4 | 三平台 | 显示缩放 200%（macOS Retina；Windows 150% 与 200%；Linux `GDK_SCALE=2`），重复 M1 的输入与跨块拖选，检查光标、选区矩形与候选窗是否对齐 | 偏差描述与截图 |
  | M5 | 三平台 | `cargo run -p rich-text --example large_document --release`；静置后记录 `open_ms`、`first_frame_ms`；连续滚动 10 秒记录帧间隔 p95；在文末段落连续输入 20 个字符记录输入延迟 p95；滚动到两张长表格并在其中编辑一次 | 设备型号、操作系统、四个数值 |
  | M6 | 三平台（VoiceOver；Narrator 与 NVDA；Orca） | 用键盘进入编辑器，读出焦点与当前段落；在复杂表格中按 Tab 和方向键移动，确认读出单元格内容与行列位置；选中文本确认读出选区；切换任务复选框确认读出状态 | 每项是否读出，读不出的内容 |
- **注意事项与陷阱**
  - 示例是开发工具，不随应用发行；窗口标题中的英文状态字不进入 `ui` 的 i18n 键表。
  - 性能测量使用 `--release`，这是允许的性能测量场景；其余验证用调试构建。
  - 人工验收未覆盖的平台在 PR 描述中写明“未验收”及原因，不得写成通过。
- **日志与 i18n**　示例只在打开窗口失败时记 `tracing::error!`。无 i18n（见上）。
- **测试**　运行第 7 节全部命令；人工步骤 M1–M6。
- **完成条件**　`cargo build -p rich-text --examples` 成功；第 7 节命令全部按预期输出；M1–M6 的记录表已填写或注明未验收原因。

## 7. 最终验收

在仓库根目录运行，预期结果如下：

| 命令 | 预期 |
|---|---|
| `cargo fmt --check` | 无输出，退出码 0 |
| `cargo build -p rich-text` | 成功，无警告 |
| `cargo build -p rich-text --examples` | 成功 |
| `cargo test -p rich-text` | 全部通过；单元测试与 `editor`、`ime`、`interaction`、`table` 四个集成测试目标均有结果，单元测试 88 passed，集成测试 42 passed（`editor` 12、`ime` 12、`interaction` 10、`table` 8） |
| `cargo clippy -p rich-text --all-targets -- --deny warnings` | 无警告，不允许任何 `expect(dead_code)` 或 `allow` 抑制 |
| `cargo metadata --format-version 1 --locked --no-deps \| jq -r '.packages[] \| select(.name == "rich-text") \| .dependencies[] \| select(.path != null) \| .name'` | 只输出 `theme`（证明不依赖 `crates/`、`types`、`logging`） |
| `cargo tree -p rich-text -e normal --prefix none --locked \| grep -E '^(logging\|types\|canvas\|workspace\|agent\|providers\|media\|local-models\|text\|connectors\|plugins\|scene\|trumanmap\|app\|ui) v'` | 无输出 |
| `cargo tree -p rich-text -e normal -i gpui-pre --locked` | 只有一棵以 `gpui-pre v0.3.15` 为根的树（多版本时该命令会报错） |
| `cargo tree -p rich-text -e normal -d --locked \| grep -E '^(gpui\|markdown\|html5ever\|markup5ever)'` | 无输出（GPUI 与解析器各只有一份） |
| `rg -n '//' library/rich-text/src library/rich-text/tests library/rich-text/examples \| rg -v 'https?://'` | 无输出（代码无注释） |

Markdown 解析器与旧 HTML 解析依赖的选型理由见 [迁移计划 §3](../MIGRATION_PLAN.md#3-模块迁移与依赖选型) 与 [rich-text 模块规格 › 允许的依赖](../modules/rich-text.md#允许的依赖)。

## 8. 待定问题

- **全局主题缺失时的退回**：本包逐帧读取全局 `AppTheme`，全局缺失时退回内置主题；是否需要这一退回由 theme 所有者确认。
- **行内 HTML 的编辑**：Markdown 段落或 GFM 单元格中的行内 HTML（如 `<br>`、`<u>`）使整个顶层块成为原样块。是否把常见行内标签映射为可编辑标记（并在写回时转为 HTML 块）需要决定；当前由 `has_opaque_blocks` 通知宿主。
- **上标与下标的显示**：Kit 的 `TextMark` 没有上下标；数据与写回保留，但显示不偏移。是否接受，或在 Kit 增加能力后补齐。

## 9. 验收映射

### 9.1 规格验收项

| 规格验收项 | 证明 |
|---|---|
| 表格：编辑含 `rowspan`、`colspan`、多段落单元格、非首行表头的旧 HTML 表格 | `table::tests::legacy_table_parses_spans_headers_and_paragraphs`、`tests/table.rs::opens_legacy_table_in_rich_mode`、`editing_cell_rewrites_only_table_block` |
| 表格：选区 | `tests/table.rs::cell_selection_is_rectangular_across_spans` |
| 表格：键盘导航 | `tests/table.rs::tab_moves_between_cells_and_adds_row_at_end`、`tests/editor.rs::shift_arrow_extends_selection_across_blocks`、人工 M6 |
| 表格：行列增删、合并、拆分 | `table::tests::insert_and_delete_rows_and_columns_respect_spans`、`merge_and_split_cells`、`merge_rejects_partial_span_cover`（宿主入口见待定问题） |
| 表格：撤销重做 | `tests/table.rs::table_edits_undo_and_redo` |
| 表格：重新打开后结构 | `tests/table.rs::written_table_reopens_with_same_structure`、`table::tests::written_table_reparses_to_same_grid` |
| 普通 GFM 表格紧凑输出 | `markdown_writer::tests::gfm_table_writes_compact_rows`、`table::tests::gfm_table_stays_compact_until_merge` |
| 中文输入法：自动化开始、更新、取消、提交 | `tests/ime.rs` 全部用例；`session::tests::composition_*` |
| 中文输入法：三平台真实窗口拼音候选、组合光标、提交后撤销、高 DPI | 人工 M1–M4 |
| 任务列表 | `tests/interaction.rs::task_checkbox_click_toggles_and_undoes`、`editing::tests::toggle_task_flips_checked`、`markdown_writer::tests::lists_keep_marker_start_and_task_state`、`html::tests::legacy_task_list_html_is_editable` |
| 跨块编辑 | `editing::tests::cross_block_selection_delete_merges_endpoints`、`tests/editor.rs::shift_arrow_extends_selection_across_blocks` |
| 撤销 | `session::tests::*undo*`、`tests/editor.rs::undo_to_original_emits_changed_and_clears_edited_source`、`tests/ime.rs::composition_commit_forms_one_undo_step` |
| 查找替换 | `search::tests` 全部用例（宿主入口见待定问题） |
| 图文粘贴 | `tests/interaction.rs::paste_*`（图片与文件交接见待定问题） |
| 素材路径授权 | `tests/interaction.rs::images_render_as_placeholder_and_emit_image_requested_once`（控件不加载图片；交回接口见待定问题） |
| 相对链接 | `tests/interaction.rs::secondary_click_on_link_emits_link_activated`（事件携带原始相对地址，由宿主解析） |
| 原文模式 | `tests/editor.rs::open_refuses_unparseable_html_table` 与任务 11 前的 `UnsupportedStructure` 分支；宿主切换在 `ui` 验收 |
| 无人为编辑时原始字节相同 | `parse::tests::unedited_fixtures_reassemble_to_identical_bytes`、`tests/editor.rs::opening_without_edits_reports_no_edited_source`、`tests/table.rs::unedited_legacy_table_round_trips_bytes` |
| 改动一个普通段落后复杂表格与图片路径不变 | `markdown_writer::tests::editing_one_paragraph_keeps_other_blocks_byte_identical`、`tests/table.rs::editing_cell_rewrites_only_table_block` |
| 性能：10 万字文档与长表格的首次布局、滚动、输入延迟 | 人工 M5 |
| 无障碍：键盘与读屏验证表格导航和选区朗读 | 人工 M6；`tests/editor.rs::editor_root_exposes_multiline_text_role` |

### 9.2 完成条件（[独立交付](../AGENTS.md#完成条件独立交付)）

| 条件 | 证明 |
|---|---|
| 1. 模块文档中的契约与代码一致 | 审阅 `src/contracts.rs`、`src/editor.rs` 的公共项与 [规格契约](../modules/rich-text.md#契约contracts) 逐项相同；额外的 `Focusable` 见待定问题 |
| 2. `cargo fmt --check`、`cargo clippy -p rich-text --all-targets -- --deny warnings`、`cargo test -p rich-text` 通过 | 第 7 节对应命令 |
| 3. 验收项通过，含旧数据往返与 `master` 行为对比 | 9.1 表；夹具为 `master:README.md`、`master:docs/readme.md`、`master:packages/skills/workflow/references/methods/assetDesign.md` 的副本与按 `serializeBlocks` 构造的样本 |
| 4. 依赖边符合规则 | 第 7 节 `cargo metadata` 与三条 `cargo tree` 命令 |
| 5. 覆盖取消、失败和进度路径 | 取消：`composition_cancel_*`；失败：`failed_serialization_rolls_back`、`open_refuses_unparseable_html_table`、`replace_rejects_stale_matches`、只读用例；进度：规格声明控件没有长任务，不适用 |
| 6. 待定问题如实列出，跳过的测试有解释 | 第 8 节；人工 M1–M6 未覆盖的平台在 PR 中注明 |
| 7. 通过范围检查 | 控件位于桌面应用内、无租户、不访问网络：图片源固定为占位、链接只发事件，由 `images_render_as_placeholder_and_emit_image_requested_once` 与 `secondary_click_on_link_emits_link_activated` 证明 |
