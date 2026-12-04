# `text`

> 状态：契约草案　优先级：P2　负责 agent：未分配　类型：业务 crate　位置：`crates/text/`

## 职责

文本与文档的**内容层**：格式识别、解码、Markdown 与富文本文档之间的转换、文档信息抽取。不含渲染与输入法（在 `rich-text` 和 `ui`）。

- **文件类型识别**：按旧版的扩展名与 MIME 优先级识别办公文档、电子书、PDF、配置和源码。
- **原文与 Markdown 往返**：保留原始字节、编码和 BOM，为编辑器提供解码文本。保存已编辑内容时保留旧格式。
- **文档抽取**：把办公文档与 PDF 抽取为文本或 Markdown，供 Agent 读取，分页读取并缓存。
- **路径解析**：Markdown 里的相对图片与链接解析为工作区相对路径，拒绝越界。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/server/src/lib/documentFormats.ts` | `documentFormats`（doc、docx、docm、xls、xlsx、xlsm、xlsb、ppt、pps、pot、pptx、pptm、ppsx、ppsm、odt、ods、odp、rtf、epub、csv、pdf 及其 MIME）；`textFormats`（txt、md、html、json、xml、yaml、toml、各语言源码等，扩展名到 MIME）；`getDocumentExtension`（扩展名优先，其次 MIME，`text/rtf` 与 `application/csv` 特例）、`getReadableFileMimeType`、`decodeTextFile` | **两张表全部条目**与判定顺序（Agent 附件与读取依赖） | 无 |
| `apps/server/package.json`、`apps/server/src/utils/documents.ts` 的 `loadDocumentParser`、`readDocument`；`apps/server/src/agent/tools/index.ts` 的 `createReadToolDefinition` 包装 | AnyDoc 0.2.4 原生包与 WASM 回退。Agent 读取按抽取后 Markdown 的行分页 | 100 MiB 输入上限、缓存 128 份且最多 32 MiB、并发合并、格式识别、错误分类与行分页 | npm／WASM 包装 |
| `packages/ext/md/src/markdownContent.ts` 的 `resolveMarkdownPath`、`captureSourceBlocks`、`mergeSourceBlocks`；`packages/ext/md/src/markdownExtensions.ts` 的 `parseMarkdownContent`、`serializeBlocks`、`compactTable` | 解析旧 Tiptap/Milkdown HTML、Markdown 与安全相对路径；按源块保留未编辑原文 | 行内混合 HTML、可编辑复杂表格、紧凑表格、原始图片 `src`；路径归一与越界拒绝 | Tiptap、`marked`、DOMPurify 和 DOM 宿主 |
| `packages/ext/txt/src/metadata.ts` 的 `extensions`；`apps/web/src/lib/workspaceFiles.ts` 的 `TextSnapshot`、`readTextSnapshot`、`writeTextSnapshot`；`apps/web/src/pages/workspace/panels/document/documentSession.ts` 的 `createDocumentSession` | 原文编辑与带编码和修订号的快照，保存绑定打开时的文件 | UTF-8、UTF-8 BOM、UTF-16LE/BE BOM 与修订冲突 | HTTP 与 Vue 扩展装载 |
| `packages/nodes/textNode/src/index.vue` 的 `textPath`；`packages/nodes/textNode/src/markdownExtensions.ts` | 正文位于 `assets/<node-id>/content.md`，磁盘冲突时可先复制编辑内容再重读 | 相对路径、Markdown 正文、冲突恢复 | Vue |

## 边界（不做什么）

- **不渲染、不处理输入**：块布局、光标、输入法在 `rich-text`；聊天气泡渲染在 `ui`。
- **不做磁盘 IO**：输入输出是字节与字符串，保存由 `app` 经 `workspace`。
- 富文本操作和渲染由已通过验收的 [rich-text](rich-text.md) 后端和 [ui](ui.md) 提供。文本存储与转换规则由本模块定义。
- 不依赖其他业务 crate。
- 不内置语言模型调用；文本生成在 `providers`。

## 允许的依赖

内部：`types`、`logging`。如富文本原型确需自有中立文档树，再同步更新本规格与 [迁移计划 §2](../MIGRATION_PLAN.md#2-rust-应用结构) 的依赖。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| Markdown 往返 | 富文本后端优先，必要时评估 `comrak` | 只在需要宿主补齐源块映射时引入，验收 GFM 表格、任务列表与混合 HTML |
| HTML 清理 | 候选 `ammonia` | 若后端不具备所需清理，清理用于渲染的副本 |
| 编码 | 标准库的严格 UTF-8、UTF-16 解码 | BOM 判定，失败返回类型化错误 |
| 文档抽取 | [AnyDoc 0.2.4 Rust 核心](https://docs.rs/anydoc/0.2.4/anydoc/) | 2026-12-05 核查：MIT。用字节 API 与旧版 `readDocument` 对照后选用 |

## 设计

### 往返策略

- `TextSource` 接管工作区快照的原始字节，单独提供严格解码的编辑缓冲。打开、预览、切换模式或撤回到完全相同的原文保持未编辑状态。无修改时，可直接跳过写入；需要导出或复制时使用原始字节。
- 编辑后按打开时的编码与 BOM 回写：无 BOM 的 UTF-8、带 BOM 的 UTF-8、带 BOM 的 UTF-16LE 或 UTF-16BE。新文件默认 UTF-8 无 BOM。无 BOM 输入按 UTF-8 严格解码，解码失败或解码后含 NUL 时返回错误并保留原文件。普通保存不会猜测无 BOM 的 UTF-16 或其他编码，也不会隐式改码或替换字符。
- 保留未改文本区段及其换行；新增行沿用首个已存在的换行样式，无换行时用 LF。富文本编辑优先复用未变源块，包括图片地址和间隔。映射无法安全定位时保留原文并提示使用原文编辑；如果要接受整篇规范化，需先对旧版保留能力完成验收，并让使用者明确选择。
- Markdown 表格保持紧凑。跨行、跨列、多段落单元格或非首行表头使用旧版混合 HTML 结构；下划线、高亮、上下标和对齐也保留。脚本与危险属性清理限于渲染数据，源字节保持独立；加载素材时由 `workspace` 检查实际路径。

### 文档抽取

首选 `Format::from_bytes`，再按旧版识别的扩展名（含无签名 CSV）回退，调用 `to_markdown_bytes`。PDF 使用这条字节到 Markdown 的路径，AnyDoc 的 `to_document` 不支持 PDF；需 OCR 的 PDF 返回页码和类型化错误，空文档或无可读文本返回对应错误。Agent 的 `offset`、`limit` 仍对应抽取结果的行。格式与错误见 [AnyDoc Format](https://docs.rs/anydoc/0.2.4/anydoc/enum.Format.html)、[AnyDoc ConvertError](https://docs.rs/anydoc/0.2.4/anydoc/enum.ConvertError.html)。

Agent 读取沿用旧版 100 MiB 限额，覆盖识别出的普通文本与可抽取文档。先验证 AnyDoc 的解压、嵌套和其他解析资源硬限额；同时限制后台工作并发。按扩展名与内容摘要合并相同请求，成功结果按 LRU 缓存，最多 128 份且正文总计最多 32 MiB；单份大于 32 MiB 按次解析。等待任务可取消；同步解析已开始时丢弃该调用者的结果并停止等待，保留工作槽直到解析结束。是否需要可硬终止的隔离执行取决于恶意或损坏文档的实测。

## 契约（Contracts）

状态：**草案，未冻结**。

### 对外提供

```rust
pub fn document_format(name: &str, mime_type: Option<&str>) -> Option<DocumentFormat>;
pub fn text_format(name: &str, mime_type: Option<&str>) -> Option<TextFormat>;
pub fn readable_mime_type(name: &str, mime_type: Option<&str>) -> Option<String>;

#[non_exhaustive]
pub enum TextEncoding { Utf8, Utf8Bom, Utf16LittleEndian, Utf16BigEndian }

pub struct TextSource { }
impl TextSource {
    pub fn decode(bytes: Vec<u8>) -> Result<Self, TextError>;
    pub fn original_bytes(&self) -> &[u8];
    pub fn decoded(&self) -> &str;
    pub fn encoding(&self) -> TextEncoding;
    pub fn encode_edit(&self, edited: &str) -> Result<Vec<u8>, TextError>;
}

pub fn resolve_relative_path(source: &str, document_path: &str) -> Result<Option<String>, TextError>;

pub struct DocumentExtractor { }
impl DocumentExtractor {
    pub fn new() -> Self;
    pub async fn extract(&self, name: &str, mime_type: Option<&str>, bytes: Vec<u8>, cancel: &CancellationToken) -> Result<ExtractedDocument, TextError>;
}

pub struct ExtractedDocument { }
impl ExtractedDocument {
    pub fn markdown(&self) -> &str;
}
```

`encode_edit` 收到相同的解码原文时返回原始字节；编辑引入非法 NUL 时返回错误。`resolve_relative_path` 返回规范化的可授权相对路径，支持的外部链接或锚点返回 `None`，非法路径或越界返回错误。`extract` 只接收已授权的文档字节。调用方识别普通文本后使用 `TextSource`，并在 Agent 读取边界应用 Pi 的行分页规则。

### 需要的端口

无。

### 事件与错误

`TextError` 的拟定稳定码：`text.unsupported_format`、`text.decode_failed`、`text.encode_failed`、`text.resource_limit`、`text.path_outside_workspace`、`text.path_invalid`、`text.needs_ocr`（页码）、`text.encrypted`、`text.missing_part`、`text.empty_document`、`text.parse_failed`、`text.cancelled`。解析错误保留原因，UI 本地化稳定码。抽取提交和结束可报告状态，同步解析期间显示不定量进度。

### 数据格式

- Markdown 和原文文件：严格使用上述四种编码，保留原始字节与 BOM。
- 文本节点正文：`assets/<node-id>/content.md`。
- 不引入新文件格式；旧 Tiptap HTML 与 Milkdown HTML 内容能被读入，不自动改写。

### 并发与线程

解码、回写编码和路径归一可在后台线程执行。抽取由有界后台工作队列执行，取消一个等待者不影响共享该转换的其他等待者。

### 稳定性

格式表只增不减；`TextError` 为 `#[non_exhaustive]`。

## 对其他模块的要求

- `app` 决定何时保存、保存哪些字节，并通过 `workspace` 落盘；打开冲突检测用 `workspace` 的修订号。
- `ui` 通过 `app` 取得解码文本并提交编辑。GPUI Kit 负责预览和流式消息渲染，见 [ui](ui.md)。
- 日志：格式、大小、耗时、页数；不记录文档内容。

## 验收与测试

以下均待执行，集成测试用 `cargo test -p text`：

- **往返**：以 `master:docs/readme.md` 和 `master:packages/ext/md/readme.md` 的文本为部分样本，补充脱敏历史 Tiptap/Milkdown 文档和小型定向样本到 `tests/fixtures/`。验证打开、预览、换模式、保存未编辑时字节一致；修改一处后未改块和附件引用仍保留，快照采用 `insta`。
- **格式表**：与 `documentFormats.ts`、`textFormats` 全部条目逐项一致（脚本导出对比）；扩展名与 MIME 判定顺序。
- **编码**：UTF-8 有／无 BOM、UTF-16LE/BE、有／无换行与 CRLF，验证原样往返和编辑后仍采用原编码。覆盖非法 UTF-8、断裂 UTF-16、无 BOM UTF-16 和 NUL；检查失败后原字节未改。
- **路径解析**：`resolveMarkdownPath` 的全部用例（协议、绝对路径、`..`、`\0`、反斜杠、URL 编码）。
- **抽取**：先用 `.doc`、`.xls`、`.xlsb`、`.ppt` 与其他旧格式临时样本，对照 AnyDoc 0.2.4 npm 结果。覆盖 TSV 按原文处理与 CSV 扩展名回退、普通／需 OCR 的 PDF、超过 100 MiB、解压限额、损坏、加密、空内容、取消、按行分页和 LRU 双上限。
- **安全**：混合 HTML 里的脚本、事件属性被清理；超大输入不耗尽内存。
- **性能**：10 MB Markdown 解析耗时与内存。

## 待定问题

- **抽取超时与隔离**：先直接使用 Rust 核心做有界后台原型。若同步解析能长时间占用工作槽，评估隔离进程及硬终止，不以等待超时表述解析已停止。
- **富文本源块映射**：候选能稳定复用源范围则采用其能力。遇到复杂表格或混合 HTML 无法对齐的案例，先验证后端补齐或原文编辑流，再由所有者确定是否允许显式整篇规范化。
