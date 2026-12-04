# `rich-text`

> 状态：契约草案　优先级：P2（轨道 D）　负责 agent：未分配　类型：library（自研通用包）　位置：`library/rich-text/`

## 职责

GPUI 富文本编辑控件及其文档树：块与行内模型、选择与光标、编辑命令、输入法、撤销、查找替换、表格与任务列表。不含 Markdown、Tiptap 数据映射（在 `text`）、也不含 Openflow 的任何格式。

- **文档树 `Document`**：块（段落、标题、引用、列表、任务列表、代码块、表格、分隔线、图片、原始 HTML 块）、行内（文本与标记：粗体、斜体、下划线、删除线、行内代码、高亮、上下标、链接）、块属性（对齐、标题级别、代码语言）。
- **选择与光标**：文本范围、跨块选择、表格单元格选择；位置以"块路径加偏移（UTF-8 字节，按字素簇移动）"表示。
- **编辑命令**：插入与删除、拆分与合并块、切换标记、切换块类型、缩进与反缩进、表格操作（行列增删、合并）、任务勾选；每条命令是数据，可撤销。
- **输入法**：预编辑（组合）文本、候选窗位置，IME 的开始与结束与撤销的交互。
- **撤销与重做**：命令级，连续输入合并，限深。
- **查找替换**：区分大小写、整词、正则可选；高亮匹配；替换一个或全部。
- **渲染与交互控件 `RichTextEditor`**：GPUI 元素，滚动、光标闪烁、拖选、双击三击选择、拖放、剪贴板（纯文本、HTML 片段由调用方转换）。

使用方：`ui`（控件）、`text`（`Document` 类型与转换）。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。旧版用 Tiptap（ProseMirror）。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `packages/ext/md/src/markdownExtensions.ts` | 编辑器扩展集合：StarterKit（段落、标题、引用、粗斜体、删除线、行内代码、代码块、列表、分隔线、历史）、任务列表、表格（含单元格合并等）、图片、高亮、上下标、对齐、查找替换；`compactTable` 的紧凑输出（在 `text`） | **功能清单就是首版范围**；表格与任务列表的编辑行为；查找替换行为 | Tiptap 与 ProseMirror 代码 |
| `packages/ext/md/src/index.vue`、`packages/nodes/textNode/src/markdownEditor.vue`、`markdownPreview.vue` | 编辑器外壳：工具栏、原文与富文本切换、查找栏、图片粘贴与拖入、相对图片与链接、预览 | 工具栏项目与快捷键、粘贴图片与拖入图片的流程（落盘由 `app`）、原文模式切换 | Vue 组件（`ui` 重做） |
| `apps/web/src/pages/workspace/panels/document/editorHost.vue`、`documentSession.ts`、`extensions.ts` | 文档宿主与会话（保存绑定打开时的文件，脏状态与错误） | 需求：控件发出 `Changed`，保存与冲突由 `app` 管 | 扩展加载 |
| `apps/web/src/lib/tiptapHost.ts` | 向 UMD 插件暴露 Tiptap | 无 | 全部 |
| 内部快捷键与行为（Tiptap 默认键位） | 回车、退格、Tab、列表缩进、Markdown 输入规则（如 `# `、`- `、`1. `、`[ ] `、反引号） | 默认键位与输入规则 | 无 |

外部参考实现：`quiet-md`（MIT，块模型与输入法）、`velotype`（Apache-2.0）；借鉴前确认许可证与署名。`gpui-component` 的 `Input`/编辑器组件可作为输入法与文本布局的起点。

## 边界（不做什么）

- **不读写 Markdown 或 HTML**：转换在 `text`；控件只处理 `Document`。
- **不做磁盘与网络**：图片以引用（`ImageSource`）出现；加载由调用方的 `ImageLoader` 回调提供。
- **不解析语法高亮**：代码块的语言只是属性，着色由调用方的 `Highlighter` 回调提供。
- **不依赖 `crates/` 与 `types`**；不依赖 `logging`（用 `tracing`）。
- **不做协同编辑**。

## 允许的依赖

内部：无。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| UI | `gpui`（git，锁定 rev） | 控件部分；`Document` 与命令放在不依赖 GPUI 的 `rich_text::model` 模块，可单独测试 |
| 文本分割 | `unicode-segmentation` | 字素簇、单词边界 |
| 双向文本与换行 | `unicode-bidi`、`unicode-linebreak` | 布局（GPUI 文本系统负责排版，这里只在需要时使用） |
| 序列化 | `serde` | `Document` 可序列化，供 `text` 与测试快照 |
| 日志 | `tracing` | |

## 设计

### 分层

```
model   Document、Selection、Command、History、Find        （不依赖 GPUI，可全覆盖测试）
view    布局缓存、光标几何、命中、绘制                        （依赖 GPUI）
input   键盘映射、输入法适配、剪贴板、拖放                   （依赖 GPUI）
```

### 文档树

`Document` 是块的有序列表；块可嵌套（列表项、引用、表格单元格）。所有节点有稳定的内部 `NodeKey`（命令与撤销用），文档内容不含它。未知结构（如原始 HTML 块）以 `RawBlock { format, source }` 保留，**不解释、不丢失**，保证 `text` 的往返。

### 命令与撤销

每条编辑动作是 `Command`；`apply(&mut Document, Command) -> Applied`，返回逆命令与受影响范围（用于增量布局）。连续的字符输入合并为一步；IME 组合期间不入撤销，提交时入一步。

### 布局与性能

增量布局：只重排受影响的块；块高度缓存，滚动只绘制可见块；长文档（10 MB 级）打开不阻塞（懒布局）。预算：输入到绘制 < 1 帧，10 万字的文档滚动保持流畅（具体见 §1.2）。

### 输入法

使用 GPUI 的输入处理器（`EntityInputHandler`）：支持 `marked_text`（预编辑）、`replace_text_in_range`、候选窗定位（`bounds_for_range`）。跨平台差异（macOS、Windows、Linux 的 IBus/Fcitx）在阶段 0 验证。

### 可访问性

块角色与标记以辅助信息导出（GPUI 提供时）；本包提供语义，不含文字。

## 契约（Contracts）

状态：**草案，未冻结**。`text` 依赖其 `Document`，两者同时冻结。

### 对外提供

```rust
pub mod model {
    #[non_exhaustive]
    pub struct Document { }
    impl Document {
        pub fn new(blocks: Vec<Block>) -> Self;
        pub fn blocks(&self) -> &[Block];
        pub fn plain_text(&self) -> String;
    }

    #[non_exhaustive]
    pub enum Block {
        Paragraph(Inline),
        Heading { level: u8, content: Inline },
        Quote(Vec<Block>),
        List { ordered: bool, start: u32, items: Vec<ListItem> },
        TaskList(Vec<TaskItem>),
        CodeBlock { language: Option<String>, text: String },
        Table(Table),
        Rule,
        Image(ImageSource),
        Raw(RawBlock),
    }

    pub struct Inline { pub runs: Vec<Run> }
    pub struct Run { pub text: String, pub marks: Marks }
    pub struct Marks { pub bold: bool, pub italic: bool, pub underline: bool, pub strike: bool, pub code: bool, pub highlight: bool, pub superscript: bool, pub subscript: bool, pub link: Option<String> }
    pub struct RawBlock { pub format: String, pub source: String }

    pub struct Selection { pub anchor: Position, pub head: Position }
    pub struct Position { pub path: Vec<usize>, pub offset: usize }

    #[non_exhaustive]
    pub enum Command { InsertText(String), DeleteBackward, DeleteForward, SplitBlock, ToggleMark(MarkName), SetBlock(BlockChange), Indent, Outdent, InsertTable { rows: usize, columns: usize }, TableEdit(TableEdit), ToggleTask, InsertImage(ImageSource), Replace { range: Selection, text: String }, Undo, Redo }

    pub struct Editor { }
    impl Editor {
        pub fn new(document: Document) -> Self;
        pub fn document(&self) -> &Document;
        pub fn selection(&self) -> &Selection;
        pub fn apply(&mut self, command: Command) -> Result<Applied, EditError>;
        pub fn find(&mut self, query: FindQuery) -> FindResults;
        pub fn replace_all(&mut self, query: &FindQuery, replacement: &str) -> usize;
    }
}

pub struct RichTextEditor { }
impl RichTextEditor {
    pub fn new(editor: Entity<model::Editor>, cx: &mut App) -> Self;
    pub fn read_only(self, value: bool) -> Self;
    pub fn on_event(self, handler: impl Fn(EditorEvent, &mut Window, &mut App) + 'static) -> Self;
    pub fn image_loader(self, loader: impl Fn(&ImageSource) -> ImageHandle + 'static) -> Self;
    pub fn highlighter(self, highlighter: impl Fn(&str, &str) -> Vec<HighlightSpan> + 'static) -> Self;
}

#[non_exhaustive]
pub enum EditorEvent { Changed, SelectionChanged, LinkActivated(String), ImageRequested, FindRequested }
```

- 命令失败（位置无效、文档结构不允许）返回 `EditError` 且**文档不变**；不 panic。
- `Document` 的 `serde` 表示用于快照与调试；它**不是**持久化格式（持久化格式是 Markdown，由 `text` 转换）。

### 需要的端口

无（回调：`image_loader`、`highlighter`）。测试里用固定返回的假回调。

### 事件与错误

`EditError`（稳定变体）：`InvalidPosition`、`InvalidStructure`、`NothingToUndo`、`NothingToRedo`、`ReadOnly`。无长任务。`ui` 不展示这些（大多是静默拒绝）；仅 `ReadOnly` 可能触发提示，由 `ui` 决定。

### 数据格式

无持久化；`Document` 的 `serde` 快照格式不保证稳定，只用于测试。

### 并发与线程

`model` 部分 `Send + Sync`，可在后台线程做查找与大文档处理；`RichTextEditor` 只在前台线程。查找替换在大文档上分段执行，不阻塞一帧以上。

### 稳定性

`Block`、`Command`、`EditorEvent`、`Document` 为 `#[non_exhaustive]`，新增块类型与命令向后兼容；`text` 对未知块类型必须有保底（`Raw`）。

## 对其他模块的要求

- `text` 把 Markdown 解析成 `Document`，保存时序列化；对不认识的结构用 `Raw`。
- `ui` 提供工具栏、查找栏与图片选择；处理 `ImageRequested`（选择文件后由 `app` 落盘，再 `InsertImage`）。
- 日志（`tracing`）：命令类型计数仅 `trace`；不记录文档内容。
- i18n：无文字；无障碍与右键菜单文案在 `ui`。

## 验收与测试

`cargo test -p rich-text`；`model` 全部为纯单元与集成测试，`view` 用 GPUI 测试上下文：

- **命令**：逐项命令的前后文档快照（`insta`）：输入、删除（含字素簇、emoji、组合字符）、拆分与合并、标记切换、块类型切换、列表缩进、表格行列增删与合并、任务勾选。
- **撤销**：每条命令撤销再重做得到原文档；输入合并；IME 组合期间与提交的撤销粒度。
- **选择**：跨块选择删除与替换；表格单元格选择。
- **输入规则**：`# `、`- `、`1. `、`[ ] `、反引号等转换，对照 Tiptap 默认行为。
- **查找替换**：大小写、整词、正则、跨 run 匹配、替换后选择与撤销。
- **属性测试**：随机命令序列后文档不变量成立（块非空规则、列表结构合法、选择有效）；撤销到底回到初始。
- **输入法**：用假输入法驱动 `marked_text` 的开始、更新、提交、取消；真实输入法（macOS、Windows、Linux）的手工清单（需要平台，CI 无法覆盖）。
- **性能**：10 万字文档的首次布局、输入延迟、滚动帧耗时（基准）。
- **往返配合 `text`**：与 `text` 的联合测试在 `text` 的验收里。
- 已覆盖项与缺口在实现后逐条标注。

## 待定问题

- **许可证与借鉴范围**：`quiet-md`（MIT）、`velotype`（Apache-2.0）及其依赖，借鉴代码前由所有者确认并保留署名。
- **文本排版引擎**：直接使用 GPUI 文本系统，还是引入 `cosmic-text`；影响选择、光标几何与双向文本。建议先用 GPUI 的，阶段 0 验证长文档与 CJK。
- **表格单元格内容**：是否允许块嵌套（列表、代码）；Markdown 表格单元格只能是行内，旧版 Tiptap 复杂表格以 HTML 保存。建议首版单元格只允许行内，复杂表格走 `Raw`。
- **输入法在各平台的行为**：阶段 0 验证，决定是否需要平台层补丁。
- **图片显示**：行内与块级、对齐与缩放；旧版能力读 `markdownExtensions.ts` 后补全。
- **与 `gpui-component` 编辑器的关系**：复用其输入与滚动，还是完全自研；影响依赖与升级成本。
