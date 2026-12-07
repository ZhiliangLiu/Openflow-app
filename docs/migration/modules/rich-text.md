# `rich-text`

> 优先级：P2（轨道 D）　负责 agent：未分配　类型：library（自研控件）　位置：`library/rich-text/`

## 职责

为文档和文本节点提供富文本编辑交互，包括输入法、跨块选择、局部撤销、任务列表、查找替换、一般表格和复杂表格。本包是自研的 GPUI 富文本编辑器控件，由 `ui` 的文档视图与画布文本节点共用。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `packages/ext/md/src/markdownExtensions.ts` 的 `markdownExtensions`、`needsHtml`、`serializeBlocks` | Tiptap 扩展及混合 HTML 回写 | 任务列表、查找替换、跨行／跨列、单元格多段落、非首行表头，以及下划线、高亮、上下标与对齐 | Tiptap、ProseMirror |
| `packages/ext/md/src/index.vue` 的 `setMode`、`editTable`、`openSearch`、`queueImages` | 工具栏、原文与富文本切换、表格编辑、图片粘贴与拖入 | 编辑行为、切换时保留编辑缓冲、图片落盘由宿主授权 | Vue 与 DOM 事件 |
| `packages/nodes/textNode/src/markdownEditor.vue` 的 `rebuild`、`run`、`updateSource`；`packages/nodes/textNode/src/markdownPreview.vue` | 画布文本节点编辑和预览 | 文本节点的工具栏、只读状态、原文模式、相对引用 | Vue 节点视图 |
| `apps/web/src/pages/workspace/panels/document/documentSession.ts` 的 `createDocumentSession` | 文档会话、草稿和磁盘修订号 | 保存绑定打开时的文件，脏状态、错误与冲突交给 `app` | 旧扩展加载与 Vue 状态 |

## 边界（不做什么）

- 磁盘修订、存储路径、原始字节和编码由 [text](text.md)、`app` 与 `workspace` 负责。
- GPUI Kit `Editor` 用于原文，`TextView` 用于预览，见 [ui](ui.md)。工具栏、状态提示和文案由 `ui` 提供。
- 富文本撤销只作用于当前文档编辑缓冲。画布命令与撤销由 [canvas](canvas.md) 持有。
- 控件将链接、图片和粘贴文件交给宿主授权；库只接收宿主给的数据，不直接读取工作区或加载远程资源。

## 允许的依赖

内部依赖为 [theme](theme.md)，提供正文、链接、选区与代码块的令牌。不依赖第三方富文本编辑器；参考项目与许可证规则见 [迁移计划 §3.3](../MIGRATION_PLAN.md#33-自研控件的参考项目)。

| 用途 | 选型 | 说明 |
|---|---|---|
| GPUI 与组件 | 与 [ui](ui.md) 统一 GPUI Kit 与 GPUI 来源 | 控件与 `ui` 交换同源 `Entity`、`Window`、`App` 类型 |
| 日志 | `tracing` | 仅记录结构降级和操作类别 |
| Markdown 解析 | `markdown` 1.0.0 | 带字节偏移的 mdast，支持 GFM 表格与任务列表；已是 `gpui-base` 依赖，与 `TextView` 预览的块边界一致。选型见 [迁移计划 §3](../MIGRATION_PLAN.md#3-模块迁移与依赖选型) |
| 旧 HTML 解析 | `html5ever` 0.27 | 解析旧版混合 HTML 块与表格；已是 `gpui-base` 依赖 |
| HTML DOM | `markup5ever_rcdom` 0.3 | `html5ever` 的 DOM 树；已是 `gpui-base` 依赖 |
| 字素与词边界 | `unicode-segmentation` | 光标移动、删除与选词；已是 `gpui-base` 依赖 |

## 设计

### 实现参考

编辑器自研。块编辑、跨块选择与输入法可参考基于 GPUI Kit 编辑器宿主接口的实现，Tiptap JSON 的无损块模型可参考不依赖 GPUI 的文档核心，见 [迁移计划 §3.3](../MIGRATION_PLAN.md#33-自研控件的参考项目)。普通 Markdown 表格只证明普通表格路径；复杂 HTML 表格、源范围保留与长表格性能是独立的验收项。

### 原文与编辑状态

编辑器只接收已解码的原文。保存由 `text` 按原编码生成字节，`app` 按磁盘修订号保存。打开、预览、切换模式及 IME 预编辑均不标记文档已改。实际编辑后以可确认的源块范围写回，保留未改的混合 HTML、图片地址和换行。不能忠实编辑的结构保留原文，由 UI 提示切到原文；此回退仍须记录为富文本兼容缺口。图片默认显示占位，宿主提供授权后的资源后再显示。

### IME、布局与可访问性

平台验收覆盖输入组合、候选窗位置、取消、替换与提交；组合过程只更新显示，实际提交形成一步撤销。测长文档、长表格的首次布局、滚动帧耗时及输入到绘制的延时。验证键盘可访问表格单元格，屏幕阅读器能读焦点和内容。嵌套元素与表格单元格须向辅助技术暴露角色和内容，三平台实测。

## 契约（Contracts）

下列为控件的最小接口草图。

### 对外提供

```rust
pub struct RichTextEditor { }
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

#[non_exhaustive]
pub enum EditorEvent {
    Changed,
    LinkActivated(String),
    ImageRequested(String),
    PasteRequested { text: Option<String>, paths: Vec<PathBuf> },
}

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

#[non_exhaustive]
pub enum InlineMark { Bold, Italic, Strike, Code, Underline, Highlight, Superscript, Subscript }

#[non_exhaustive]
pub enum BlockStyle { Paragraph, Heading(u8), CodeBlock }

#[non_exhaustive]
pub enum ListStyle { Bullet, Ordered, Task }

#[non_exhaustive]
pub enum TextAlignment { Left, Center, Right, Justify }

#[non_exhaustive]
pub enum TableCommand {
    InsertRowBefore, InsertRowAfter, DeleteRow,
    InsertColumnBefore, InsertColumnAfter, DeleteColumn,
    MergeCells, SplitCell, DeleteTable,
}

#[non_exhaustive]
pub struct SearchSummary { pub matches: usize, pub current: Option<usize> }
```

`open` 遇到编辑器不能忠实编辑的结构时返回 `UnsupportedStructure`，由宿主沿用原文编辑器。`Changed` 表示已提交的编辑变化；`edited_source` 仅提供成功结束的编辑结果，编辑被撤回至原内容时为空。只读状态保留选择、浏览和复制。

`has_opaque_blocks` 在文档含只读原样块时为真，宿主据此提示可切换原文。`execute` 是工具栏、菜单与快捷键共用的命令入口；`Table` 命令作用于光标所在表格。查找与替换命令由宿主驱动：`find` 选中下一个匹配并返回总数与当前序号，`replace_current` 替换当前匹配，`replace_all` 替换全部，三者都形成一个撤销步骤。`provide_image` 把宿主授权后的图片交回控件，`source` 与 `ImageRequested` 携带的地址一致。

### 需要的端口

无跨模块 Rust 端口。宿主解释链接、图片与粘贴/拖入事件，并通过 `provide_image` 交回已授权的图片、通过 `execute(InsertText/InsertMarkdown/InsertImage)` 完成插入。

### 事件与错误

控件返回 `UnsupportedStructure`、`InvalidEdit` 与 `ReadOnly`。失败命令保留编辑缓冲与选区；`ui` 把需显示的错误映射到本地化文案。图片加载结果由宿主经 `provide_image` 交回。控件无独立的长任务。

### 数据格式

持久化格式见 [text](text.md)。编辑器的块树、选择和撤销栈是临时状态。

### 并发与线程

GPUI 编辑状态和事件在前台使用。宿主在后台读取或解码图片、准备大文档，完成后将资源交回前台；关闭编辑器时撤销订阅和无用资源请求。

### 稳定性

事件和错误取非穷尽枚举。契约随宿主集成验证确定。

## 对其他模块的要求

- `ui` 安装快捷键、记录输入状态、实现工具栏和查找界面，调用 `app` 保存和打开资源。
- `text` 负责原始字节与编码规则；宿主只用实际编辑后的结果更新文档。
- 日志保留结构降级或操作类别，高频计数用 `trace`。禁止记录原文、搜索文本、链接和图片数据。

## 验收与测试

验收项如下。运行 `cargo test -p rich-text`，宿主集成在 `ui` 验收，数据往返在 [text](text.md) 验收。

- **表格**：编辑含 `rowspan`、`colspan`、单元格多段落与非首行表头的旧 HTML 表格。检查选区、键盘导航、行列增删、合并、拆分、撤销重做与重新打开后结构。普通 GFM 表格单独验证紧凑输出。
- **中文输入法**：自动化验证开始、更新、取消和提交，然后在 macOS、Windows、Linux（IBus 或 Fcitx）的真实窗口验证拼音候选、组合光标、提交后的撤销和高 DPI。
- **行为与数据**：任务列表、跨块编辑、撤销、查找替换、图文粘贴、素材路径授权、相对链接与原文模式。无人为编辑时原始字节相同，改动一个普通段落后原有复杂表格与图片路径仍相同。
- **性能与无障碍**：真实窗口测 10 万字文档与长表格的首次布局、滚动、输入延迟。键盘与系统屏幕阅读器手工验证表格导航和选区朗读。

## 待定问题

- **行内 HTML 的编辑**：Markdown 段落或 GFM 单元格中的行内 HTML（如 `<br>`、`<u>`）使整个顶层块成为原样块。是否把常见行内标签映射为可编辑标记并在写回时转为 HTML 块，待定；当前行为由 `has_opaque_blocks` 告知宿主。
