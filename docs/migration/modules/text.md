# `text`

> 状态：契约草案　优先级：P2　负责 agent：未分配　类型：业务 crate　位置：`crates/text/`

## 职责

文本与文档的**内容层**：格式识别、解码、Markdown 与富文本文档之间的转换、文档信息抽取。不含渲染与输入法（在 `rich-text` 和 `ui`）。

- **文件类型识别**：文档格式表（办公文档、电子书、PDF）、文本格式表（数百种源码与配置扩展名）、按扩展名与 MIME 判定、文本字节解码（编码探测、BOM）。
- **Markdown ↔ 文档树**：把 Markdown（含 GFM 表格、任务列表、混合 HTML）解析为 `rich-text` 使用的文档树，以及反向序列化；旧文档原样往返，只打开不改写。
- **文档抽取**：把办公文档与 PDF 抽取为文本或 Markdown，供 Agent 读取，分页读取并缓存。
- **聊天渲染用解析**：消息 Markdown 的块解析（流式增量）供 `ui` 渲染。
- **路径解析**：Markdown 里的相对图片与链接解析为工作区相对路径，拒绝越界。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/server/src/lib/documentFormats.ts` | `documentFormats`（doc、docx、docm、xls、xlsx、xlsm、xlsb、ppt、pps、pot、pptx、pptm、ppsx、ppsm、odt、ods、odp、rtf、epub、csv、pdf 及其 MIME）；`textFormats`（txt、md、html、json、xml、yaml、toml、各语言源码等，扩展名到 MIME）；`getDocumentExtension`（扩展名优先，其次 MIME，`text/rtf` 与 `application/csv` 特例）、`getReadableFileMimeType`、`decodeTextFile` | **两张表全部条目**与判定顺序（Agent 附件与读取依赖） | 无 |
| `apps/server/src/utils/documents.ts` | `readDocument`：用 anydoc 抽取文档；分页复用解析结果，最多缓存 128 份、32 MiB 正文，更大的文档按次解析；解析器有资源限制，超限报"文档超过解析器的安全资源限制"；无原生包的平台用同步 WASM（会阻塞线程） | 缓存策略与上限；资源限制与错误；分页读取语义 | anydoc 本身（见待定问题）、WASM 回退 |
| `packages/ext/md/src/markdownContent.ts`、`markdownExtensions.ts`、`metadata.ts`、`readme.md` | Markdown 文档扩展：`resolveMarkdownPath`（http、https、mailto、锚点放行；绝对路径与带协议路径拒绝；`..` 超出文档所在目录之上报"文件路径超出工作区"；URL 解码，拒绝 `\0`）；`parseMarkdownContent`（兼容旧 Tiptap HTML、已保存的 Milkdown HTML 与普通 Markdown，保留原始图片 `src`；任务列表识别 `li` 的复选框；`<pre>` 内代码保护）；`compactTable`（紧凑表格输出，补位空格只在单元格末尾且至少两个）；扩展：StarterKit、Markdown、任务列表、表格、图片、高亮、上下标、对齐、查找替换；"旧文档的下划线、高亮、上下标、对齐、复杂表格仍以混合 HTML 保存，仅打开或切换模式不自动改写" | **全部往返规则**：紧凑表格、混合 HTML 保留、不自动改写、相对路径规则、图片 `src` 原样 | Tiptap、`marked`、DOMPurify、DOM 操作（改为纯数据解析与清理库） |
| `packages/ext/txt/src/` | 纯文本扩展（`.txt`） | 行为：按原文编辑 | 属于 `ui` / `rich-text` |
| `packages/nodes/textNode/src/`（`markdownContent.ts`、`markdownExtensions.ts`、`markdownEditor.vue`、`markdownPreview.vue`）、`readme.md` | 文本节点：正文自动保存到节点目录 `content.md`，下载为 `.md`；磁盘冲突时可先复制再重读；输出节点当前完整 Markdown；富文本编辑会规范化 Markdown，需保留原始 HTML 时用原文模式 | 数据位置与格式（`content.md`）、冲突处理语义 | Vue 组件 |
| `apps/web/src/pages/workspace/panels/document/documentSession.ts`、`extensions.ts`、`editorHost.vue` | 文档会话：保存始终绑定打开时的目录和文件（排队期间切换标签不改变写入目标）；脏状态、错误、已删除；扩展与后缀关联 | 保存绑定语义与状态机（部分在 `app`，部分在 `ui`） | 扩展加载机制（改由 `plugins`） |
| `apps/web/src/lib/tiptapHost.ts` | 把 Tiptap 等宿主依赖暴露给 UMD 插件 | 无 | 全部 |
| `apps/web/src/components/messageMarkdown.vue`、`markdownOverlays.ts` | 聊天消息的 Markdown 渲染与叠加层 | 渲染的语法范围（GFM、代码块高亮、数学公式是否支持待核对） | 属于 `ui` |

## 边界（不做什么）

- **不渲染、不处理输入**：块布局、光标、输入法在 `rich-text`；聊天气泡渲染在 `ui`。
- **不做磁盘 IO**：输入输出是字节与字符串，保存由 `app` 经 `workspace`。
- **不决定编辑命令**：富文本编辑命令（加粗、插入表格）属于 `rich-text` 的文档树与命令；本模块只做格式转换。
- 不依赖其他业务 crate。
- 不内置语言模型调用；文本生成在 `providers`。

## 允许的依赖

内部：`types`、`logging`、`rich-text`（`library/`）。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| Markdown 解析（渲染与流式） | `pulldown-cmark` | 事件流，适合聊天渲染与增量 |
| Markdown 往返 | `comrak` | AST 可回写，支持 GFM 表格与任务列表 |
| HTML 清理 | `ammonia` | 替代 DOMPurify，用于混合 HTML 与链接清理 |
| 编码探测 | `chardetng`、`encoding_rs` | `decodeTextFile` |
| 文档抽取 | 表格：`calamine`；PDF：`pdfium-render`；docx、pptx、odt、epub：`zip` + `quick-xml` 自写；rtf：待评估 | 见待定问题，备选 `kreuzberg` |
| 序列化 | `serde` | |
| 语法高亮 | `tree-sitter`（在 `ui` 使用） | 本模块只给语言识别 |

## 设计

### 文档树

文档树由 `library/rich-text` 定义（块、行内、标记、属性），`text` 依赖它并提供 `Markdown ↔ Document` 转换。依赖边 `text → rich-text` 是"业务 crate 依赖 `library/` 包"，符合 [`../AGENTS.md`](../AGENTS.md) 规则 1；`rich-text` 不依赖 `text`，Tiptap 数据映射与 Markdown 都留在 `text`。该依赖边需要同步写入 `MIGRATION_PLAN.md` §2（规则 7）。

### 往返策略

- 打开：Markdown 文本解析为文档树的同时，保留**源文本**与每个节点的"来源范围"。
- 保存：如果文档树自打开后没有被修改，保存的是**原始字节**；被修改的部分按块重新序列化，未修改的块用原文（块级差异保存），避免规范化带来的整篇改写。
- 混合 HTML（下划线、高亮、上下标、对齐、复杂表格）作为"原始 HTML 行内/块"节点保留，不被转成 Markdown 语法。
- 紧凑表格：序列化时单元格不补位，分隔行使用 `---`。

### 文档抽取

输入字节与扩展名，输出 `ExtractedDocument`（按页或节的文本、表格转 Markdown、元数据）；有解析资源限制（最大页数、最大字符、最大时间）；结果可分页读取，缓存最多 128 份、32 MiB 正文（内存缓存，进程内）。解析在后台线程，可取消。

## 契约（Contracts）

状态：**草案，未冻结**。

### 对外提供

```rust
pub fn document_format(name: &str, mime_type: Option<&str>) -> Option<DocumentFormat>;
pub fn text_format(name: &str, mime_type: Option<&str>) -> Option<TextFormat>;
pub fn readable_mime_type(name: &str, mime_type: Option<&str>) -> Option<&'static str>;
pub fn decode_text(bytes: &[u8]) -> DecodedText;

pub fn parse_markdown(source: &str, options: MarkdownOptions) -> MarkdownDocument;

pub struct MarkdownDocument { }
impl MarkdownDocument {
    pub fn document(&self) -> &rich_text::Document;
    pub fn to_markdown(&self, document: &rich_text::Document) -> String;
    pub fn source(&self) -> &str;
}

pub fn resolve_relative_path(source: &str, document_path: &str) -> Result<Option<String>, TextError>;

pub struct DocumentExtractor { }
impl DocumentExtractor {
    pub fn new(limits: ExtractionLimits) -> Self;
    pub async fn extract(&self, name: &str, bytes: Vec<u8>, cancel: &CancellationToken) -> Result<ExtractedDocument, TextError>;
    pub fn page(&self, id: &ExtractionId, offset: usize, limit: usize) -> Option<ExtractedPage>;
}

pub struct StreamingMarkdown { }
impl StreamingMarkdown {
    pub fn new() -> Self;
    pub fn push(&mut self, delta: &str) -> Vec<MarkdownBlock>;
    pub fn finish(self) -> Vec<MarkdownBlock>;
}
```

`rich_text::Document` 是 `rich-text` 的公开类型，本模块的契约因此依赖 `rich-text` 的契约，需要同时冻结。

### 需要的端口

无。

### 事件与错误

`TextError`（稳定码）：`text.unsupported_format`、`text.decode_failed`、`text.resource_limit`（对应"文档超过解析器的安全资源限制"）、`text.path_outside_workspace`、`text.path_invalid`、`text.parse_failed`、`text.cancelled`。

### 数据格式

- Markdown 文件：任意编码文本，UTF-8 优先，带 BOM 的保留 BOM；换行风格保留。
- 文本节点正文：节点目录下的 `content.md`。
- 不引入新文件格式；旧 Tiptap HTML 与 Milkdown HTML 内容能被读入，不自动改写。

### 并发与线程

纯函数式 API，线程安全；抽取与大文档解析在后台线程执行，调用方不在 UI 线程等待；流式解析器是单线程对象。

### 稳定性

格式表只增不减；`TextError` 为 `#[non_exhaustive]`。

## 对其他模块的要求

- `app` 决定何时保存、保存哪些字节，并通过 `workspace` 落盘；打开冲突检测用 `workspace` 的修订号。
- `ui` 与 `rich-text` 使用 `MarkdownDocument` 完成"打开、编辑、保存"；聊天渲染用 `StreamingMarkdown`。
- 日志：格式、大小、耗时、页数；不记录文档内容。

## 验收与测试

`cargo test -p text`：

- **往返**：`tests/fixtures/` 里放 master 的真实文档（含混合 HTML、紧凑表格、任务列表、代码块、相对图片、旧 Tiptap HTML、Milkdown HTML；已脱敏）；**未修改则字节级相同**，修改一处只影响该块；用 `insta` 固定解析树。
- **格式表**：与 `documentFormats.ts`、`textFormats` 全部条目逐项一致（脚本导出对比）；扩展名与 MIME 判定顺序。
- **解码**：UTF-8、BOM、GBK、Shift-JIS、UTF-16 样本；二进制误判。
- **路径解析**：`resolveMarkdownPath` 的全部用例（协议、绝对路径、`..`、`\0`、反斜杠、URL 编码）。
- **抽取**：每种格式一份小样本；资源限制触发；取消；分页；缓存上限与淘汰。
- **流式**：分片到达的 Markdown 与整体解析结果一致；未闭合代码块与表格的中间状态。
- **安全**：混合 HTML 里的脚本、事件属性被清理；超大输入不耗尽内存。
- **性能**：10 MB Markdown 解析耗时与内存。

## 待定问题

- **文档抽取库**：旧版用 anydoc（当时已无法核实其来源与活跃度）。选项：自写（zip + quick-xml）、`kreuzberg`、`pdfium-render` 加 `calamine`。需要核对许可证与 Star，建议组合方案并覆盖旧版支持的全部扩展名。
- **块级差异保存的实现复杂度**：需要源码范围映射；也可以退一步，仅"未修改则原样、修改则整篇规范化并提示"。需要所有者决定可接受的改写程度。
- **数学公式、脚注、定义列表**：旧版 `marked` 与 Tiptap 的支持范围，需要核对后确定 `comrak` 选项。
- **富文本文档格式本身**：旧版 `.md` 之外有无其他富文本保存格式（如 `.tiptap`），读完 `packages/ext/*` 后补充。
- **`rich-text` 的文档树契约**：本模块依赖其冻结。
