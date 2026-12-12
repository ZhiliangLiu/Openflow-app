# `text`

> Priority: P2 · Responsible agent: unassigned · Type: business crate · Location: `crates/text/`

## Responsibilities

The **content layer** for text and documents: format detection, decoding, conversion between Markdown and rich-text documents, and document information extraction. It does not include rendering or input methods (those are in `rich-text` and `ui`).

- **File type detection**: detect office documents, ebooks, PDFs, configuration and source code by extension and MIME priority, as in the legacy version.
- **Original text and Markdown round trip**: preserve original bytes, encoding and BOM, and provide decoded text to the editor. Preserve the legacy format when saving edited content.
- **Document extraction**: extract office documents and PDFs into text or Markdown for the Agent to read, read in pages and cache.
- **Path resolution**: resolve relative images and links in Markdown to workspace-relative paths and reject escapes.

## master reference

Paths are relative to the repository root; view them with `git show master:<path>`.

| Path | Content | Keep | Discard |
|---|---|---|---|
| `apps/server/src/lib/documentFormats.ts` | `documentFormats` (doc, docx, docm, xls, xlsx, xlsm, xlsb, ppt, pps, pot, pptx, pptm, ppsx, ppsm, odt, ods, odp, rtf, epub, csv, pdf and their MIME types); `textFormats` (txt, md, html, json, xml, yaml, toml, source code in various languages, etc., extension to MIME); `getDocumentExtension` (extension first, then MIME, with special cases `text/rtf` and `application/csv`), `getReadableFileMimeType`, `decodeTextFile` | **All entries of both tables** and the decision order (Agent attachments and reading depend on them) | None |
| `apps/server/package.json`, `loadDocumentParser` and `readDocument` in `apps/server/src/utils/documents.ts`; the `createReadToolDefinition` wrapper in `apps/server/src/agent/tools/index.ts` | The AnyDoc 0.2.4 native package and WASM fallback. Agent reads paginate by line over the extracted Markdown | 100 MiB input limit, cache of 128 entries capped at 32 MiB, concurrent merging, format detection, error classification and line pagination | npm/WASM wrapping |
| `resolveMarkdownPath`, `captureSourceBlocks`, `mergeSourceBlocks` in `packages/ext/md/src/markdownContent.ts`; `parseMarkdownContent`, `serializeBlocks`, `compactTable` in `packages/ext/md/src/markdownExtensions.ts` | Parse legacy Tiptap/Milkdown HTML, Markdown and safe relative paths; preserve unedited original text per source block | Inline mixed HTML, editable complex tables, compact tables, original image `src`; path normalization and escape rejection | Tiptap, `marked`, DOMPurify and the DOM host |
| `extensions` in `packages/ext/txt/src/metadata.ts`; `TextSnapshot`, `readTextSnapshot`, `writeTextSnapshot` in `apps/web/src/lib/workspaceFiles.ts`; `createDocumentSession` in `apps/web/src/pages/workspace/panels/document/documentSession.ts` | Original-text editing and snapshots with encoding and revision number; saves bind to the file as opened | UTF-8, UTF-8 BOM, UTF-16LE/BE BOM and revision conflicts | HTTP and Vue extension loading |
| `textPath` in `packages/nodes/textNode/src/index.vue`; `packages/nodes/textNode/src/markdownExtensions.ts` | The body lives at `assets/<node-id>/content.md`; on a disk conflict the edited content can be copied first and then re-read | Relative paths, Markdown body, conflict recovery | Vue |

## Boundaries (what this module does not do)

- **Does not render or handle input**: block layout, caret and input methods are in `rich-text`; chat bubble rendering is in `ui`.
- **Does not do disk IO**: input and output are bytes and strings; saving is done by `app` through `workspace`.
- Rich-text operations and rendering are provided by the in-house [rich-text](rich-text.md) and [ui](ui.md). Text storage and conversion rules are defined by this module.
- Does not depend on other business crates.
- Ships no language model calls; text generation is in `providers`.

## Allowed dependencies

Internal: `types`, `logging`. If the rich-text prototype genuinely needs its own neutral document tree, update this spec and the dependency in [migration plan §2](../../migration/MIGRATION_PLAN.md#2-rust-application-structure) at the same time. Third-party:

| Purpose | Choice | Notes |
|---|---|---|
| Markdown round trip | Rich-text backend first; evaluate `comrak` only if needed | Introduce it only when the host must supply source block mapping; accept GFM tables, task lists and mixed HTML |
| HTML sanitization | Candidate `ammonia` | Use it only if the backend lacks the needed sanitization; sanitize the copy used for rendering |
| Encoding | The standard library's strict UTF-8 and UTF-16 decoding | BOM detection; failures return typed errors |
| Document extraction | [AnyDoc 0.2.4 Rust core](https://docs.rs/anydoc/0.2.4/anydoc/) | MIT. Compare the byte API against the legacy `readDocument` before choosing it |

## Design

### Round-trip strategy

Adds a Markdown source range scan with no GPUI dependency, returning bounded YAML front matter fields, headings/explicit anchors and body ranges of scannable references. Parsing uses the `markdown =1.0.0` already pinned by `rich-text` (GFM plus front matter constructs, mdast with source positions), consistent with the editor's understanding; it excludes code, HTML and link destinations. The ` {#id}` at the end of a heading is recognized from the heading text by this module. `app` hands the ranges and the original text at the same revision to the [semantic index](project-model.md#markdown). Rich text still preserves original blocks through `rich-text`; after the cutover, generated output is carried by the result manifest.

- `TextSource` takes ownership of the workspace snapshot's original bytes and separately provides a strictly decoded edit buffer. Opening, previewing, switching modes or undoing back to exactly the original text keeps the unedited state. When nothing was modified, the write can be skipped entirely; the original bytes are used for export or copy.
- After editing, write back with the encoding and BOM from opening: UTF-8 without BOM, UTF-8 with BOM, UTF-16LE with BOM or UTF-16BE with BOM. New files default to UTF-8 without BOM. Input without a BOM is decoded strictly as UTF-8; on decode failure or a NUL after decoding, return an error and keep the original file. A normal save never guesses BOM-less UTF-16 or other encodings, and never implicitly changes the encoding or replaces characters.
- Preserve unmodified text spans and their line endings; new lines follow the first existing line ending style, or LF when there is none. Rich-text editing reuses unchanged source blocks first, including image addresses and spacing. When mapping cannot safely locate content, keep the original text and prompt the user to edit the source; accepting whole-document normalization requires acceptance of the legacy preservation capability first and an explicit user choice.
- Keep Markdown tables compact. Row spans, column spans, multi-paragraph cells or a header that is not in the first row use the legacy mixed HTML structure; underline, highlight, superscript, subscript and alignment are also preserved. Script and dangerous attribute sanitization is limited to rendered data and keeps source bytes separate; `workspace` checks actual paths when loading assets.

### Document extraction

Prefer `Format::from_bytes`, then fall back to the extension detected the legacy way (including CSV without a signature), and call `to_markdown_bytes`. PDFs use this byte-to-Markdown path because AnyDoc's `to_document` does not support PDF; PDFs that need OCR return the page number and a typed error, and empty documents or documents without readable text return the corresponding error. The Agent's `offset` and `limit` still refer to lines of the extracted result. For formats and errors see [AnyDoc Format](https://docs.rs/anydoc/0.2.4/anydoc/enum.Format.html) and [AnyDoc ConvertError](https://docs.rs/anydoc/0.2.4/anydoc/enum.ConvertError.html).

Agent reads follow the legacy 100 MiB limit, covering detected plain text and extractable documents. First verify AnyDoc's hard limits on decompression, nesting and other parsing resources; also limit background work concurrency. Merge identical requests by extension and content digest, cache successful results in an LRU of at most 128 entries and at most 32 MiB of body text in total; parse a single document above 32 MiB per call. Queued work is cancellable; once synchronous parsing has started, discard that caller's result and stop waiting, keeping the work slot until parsing ends. Whether hard-terminable isolated execution is needed depends on measurements with malicious or corrupt documents.

## Contracts

### What this module provides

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

pub const MAX_FRONT_MATTER_BYTES: usize;

pub fn scan_markdown(source: &str) -> MarkdownScan;

#[non_exhaustive]
pub struct MarkdownScan { }
impl MarkdownScan {
    pub fn front_matter(&self) -> Option<&FrontMatter>;
    pub fn headings(&self) -> &[MarkdownHeading];
    pub fn scannable_ranges(&self) -> &[Range<usize>];
    pub fn errors(&self) -> &[MarkdownError];
    pub fn is_valid(&self) -> bool;
}

#[non_exhaustive]
pub struct FrontMatter { }
impl FrontMatter {
    pub fn block_range(&self) -> Range<usize>;
    pub fn content_range(&self) -> Range<usize>;
    pub fn id(&self) -> &FrontMatterText;
    pub fn kind(&self) -> &FrontMatterText;
    pub fn name(&self) -> &FrontMatterText;
    pub fn summary(&self) -> Option<&FrontMatterText>;
    pub fn aliases(&self) -> &[FrontMatterText];
    pub fn section_aliases(&self) -> &[SectionAliases];
}

#[non_exhaustive]
pub struct FrontMatterText { }
impl FrontMatterText {
    pub fn text(&self) -> &str;
    pub fn range(&self) -> Range<usize>;
}

#[non_exhaustive]
pub struct SectionAliases { }
impl SectionAliases {
    pub fn section(&self) -> &FrontMatterText;
    pub fn aliases(&self) -> &[FrontMatterText];
}

#[non_exhaustive]
pub struct MarkdownHeading { }
impl MarkdownHeading {
    pub fn depth(&self) -> u8;
    pub fn range(&self) -> Range<usize>;
    pub fn text_range(&self) -> Range<usize>;
    pub fn section_range(&self) -> Range<usize>;
    pub fn anchor(&self) -> Option<&MarkdownAnchor>;
}

#[non_exhaustive]
pub struct MarkdownAnchor { }
impl MarkdownAnchor {
    pub fn id(&self) -> &str;
    pub fn range(&self) -> Range<usize>;
    pub fn id_range(&self) -> Range<usize>;
}

#[non_exhaustive]
pub enum MarkdownError { }

impl MarkdownError {
    pub fn code(&self) -> ErrorCode;
    pub fn range(&self) -> Range<usize>;
    pub fn related_range(&self) -> Option<Range<usize>>;
}
```

The scan data types are `#[non_exhaustive]`, have private fields and implement `Default`; `MarkdownError` is `#[non_exhaustive]`. `scan_markdown` returns UTF-8 byte ranges into the same source. It validates the front matter structure: allowed keys, required fields, scalar shapes, duplicate keys, YAML tags, anchors and aliases, multiple documents and the 16 KiB cap. The `kind` vocabulary and the rule that a `section_aliases` entry targets an existing anchor are semantic rules that [project-model](project-model.md#markdown) applies. The scan reports an invalid or duplicated heading anchor and keeps an invalid anchor-shaped suffix as literal heading text. A heading section runs from its heading to the next heading of the same or higher depth or to the end of the source. Scannable ranges exclude the front matter, fenced and indented code, inline code, HTML blocks, images and link destinations, and keep link labels; a heading text range excludes the anchor suffix and may contain inline markup. `front_matter` is `None` when the front matter has any structural error.

`encode_edit` returns the original bytes when it receives the same decoded original text; it returns an error when an edit introduces an invalid NUL. `resolve_relative_path` returns the normalized, authorizable relative path, returns `None` for a supported external link or anchor, and returns an error for an invalid path or an escape. `extract` only accepts authorized document bytes. Callers that detect plain text use `TextSource` and paginate by line at the host tool's read boundary.

### Required ports

None.

### Events and errors

Proposed stable codes for `TextError`: `text.unsupported_format`, `text.decode_failed`, `text.encode_failed`, `text.resource_limit`, `text.path_outside_workspace`, `text.path_invalid`, `text.needs_ocr` (page number), `text.encrypted`, `text.missing_part`, `text.empty_document`, `text.parse_failed`, `text.cancelled`. Parse errors keep their cause; the UI localizes stable codes. Extraction submission and completion may report status; show indeterminate progress while parsing synchronously.

Markdown scan errors use the `text.markdown_` prefix: `front_matter_unclosed`, `front_matter_too_large`, `front_matter_invalid_yaml`, `front_matter_not_mapping`, `front_matter_unknown_key`, `front_matter_duplicate_key`, `front_matter_missing_field`, `front_matter_invalid_value`, `front_matter_tag`, `front_matter_anchor`, `front_matter_alias`, `front_matter_multiple_documents`, `anchor_invalid`, `anchor_duplicate` and `parse_failed`. A duplicate anchor reports the first occurrence as the related range.

### Data formats

- Markdown and original-text files: strictly the four encodings above, preserving original bytes and BOM.
- Text node body: `assets/<node-id>/content.md`.
- Introduce no new file format; legacy Tiptap HTML and Milkdown HTML content can be read in and is not rewritten automatically.

### Concurrency and threading

Decoding, write-back encoding and path normalization may run on background threads. Extraction runs on a bounded background work queue; cancelling one waiter does not affect other waiters sharing the same conversion.

### Stability

The format tables only grow; `TextError` is `#[non_exhaustive]`.

## Requirements for other modules

- `app` decides when to save and which bytes to save, and writes them through `workspace`; open conflict detection uses `workspace` revision numbers.
- `ui` obtains decoded text and submits edits through `app`. GPUI Kit handles previews and streaming message rendering; see [ui](ui.md).
- Logging: format, size, duration and page count; never record document content.

## Acceptance and tests

Acceptance items follow; integration tests use `cargo test -p text`:

- **Round trip**: use the text of `master:docs/readme.md` and `master:packages/ext/md/readme.md` as part of the samples, and add sanitized historical Tiptap/Milkdown documents and small targeted samples under `tests/fixtures/`. Verify that opening, previewing, switching modes and saving without edits keep the bytes identical; after changing one place, unmodified blocks and attachment references are still preserved, and snapshots use `insta`.
- **Format tables**: match every entry of `documentFormats.ts` and `textFormats` item by item (compare a script export); extension and MIME decision order.
- **Encoding**: UTF-8 with and without BOM, UTF-16LE/BE, with and without line endings and with CRLF; verify identical round trips and that edits keep the original encoding. Cover invalid UTF-8, broken UTF-16, BOM-less UTF-16 and NUL; check that the original bytes are unchanged after a failure.
- **Path resolution**: all cases of `resolveMarkdownPath` (protocol, absolute path, `..`, `\0`, backslash, URL encoding).
- **Extraction**: first use temporary samples in `.doc`, `.xls`, `.xlsb`, `.ppt` and other legacy formats and compare against AnyDoc 0.2.4 npm results. Cover TSV handled as original text and the CSV extension fallback, ordinary and OCR-needed PDFs, over 100 MiB, decompression limits, corrupt, encrypted, empty content, cancellation, line pagination and both LRU caps.
- **Security**: scripts and event attributes in mixed HTML are sanitized; extremely large input does not exhaust memory.
- **Performance**: parse time and memory for 10 MB of Markdown.

## Open questions

- **Extraction timeout and isolation**: first build a bounded background prototype directly on the Rust core. If synchronous parsing can occupy a work slot for a long time, evaluate an isolated process with hard termination; never describe parsing as stopped merely because a wait timed out.
- **Rich-text source block mapping**: adopt it if [rich-text](rich-text.md) can reliably reuse source ranges. For cases where complex tables or mixed HTML cannot be aligned, first verify how rich-text handles them or the source-editing flow, then let the owner decide whether explicit whole-document normalization is allowed.
