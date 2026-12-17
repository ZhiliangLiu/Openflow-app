# rich-text task breakdown

## 1. Overview

`rich-text` is the in-house GPUI rich-text editor control, shared by the `ui` document view and canvas text nodes to edit Markdown and legacy mixed HTML. The control only accepts already-decoded original text and records source ranges per top-level block: unmodified blocks are written back as-is and modified blocks are re-serialized; it also handles Chinese input methods, cross-block selection, partial undo, task lists, find and replace, and complex tables. Behavior, contracts and acceptance follow the [rich-text spec](../../architecture/modules/rich-text.md); persistence and encoding boundaries are in [text](../../architecture/modules/text.md), host responsibilities are in [ui](../../architecture/modules/ui.md), and color tokens are in [theme](../../architecture/modules/theme.md).

Terms used in this document:

| Term | Meaning |
|---|---|
| Block | A top-level unit of a `SourceDocument`, corresponding to a direct child of the Markdown parse tree root |
| Gap before a block | The original-text bytes between the end of the previous block and the start of this block, usually a blank line; the gap of the first block is the document leading text |
| Original block | A block that has a source range and whose current content equals the content at open time (the baseline); serialization takes its original-text slice directly |
| Opaque block | `BlockContent::Opaque`: a block the editor does not edit but preserves as-is and shows read-only (front matter, link definitions, raw HTML, etc.) |
| Leaf | A run of inline text that can hold a caret (a paragraph, heading, code block body, list item paragraph or table cell paragraph); an image occupies one `U+FFFC` in the leaf text |
| Leaf key | The `u64` produced by `leaf_key(block, leaf)`, handed to GPUI Kit `editor_host` to exchange geometry information |
| Transaction | `Transaction`: replaces a continuous run of blocks in the document as a whole with another set of blocks, carrying before and after selections, and is reversible |
| Composition | Input method pre-editing (marked text). During composition only the display changes, not the document |

## 2. Implementer rules

- Modify only the paths listed in the "Files" field of the current task. Write no comments in code (including `///` and `//!`); attributes such as `#[expect(..., reason = "...")]` do not count as comments. Outside tests, do not use `unwrap`, `expect`, `panic!`, `unreachable!`, `todo!` or `unimplemented!`, do not write `unsafe`, and do not discard the result of a fallible call with `let _ =`.
- Add no dependencies. Use only the dependencies that task 1 writes into `library/rich-text/Cargo.toml`; no task other than task 1 changes `library/rich-text/Cargo.toml` or `Cargo.lock`; the root `Cargo.toml` is modified only by T1 of the theme task sheet.
- GPUI is obtained only through `gpui-kit`: `use gpui_kit::{...}` gives GPUI types, components are in `gpui_kit::component`, and the base layer is in `gpui_kit::base`. Do not depend on or reference the `gpui` or `gpui-pre` package names directly.
- `library/` packages do not depend on any crate under `crates/`, nor on `types` or `logging`. Logging uses `tracing` macros directly with structured fields and does not override the default target. Never log original text, leaf text, search terms, link addresses, image addresses or image data at any level; log only IDs, counts, byte counts, durations and fixed category strings. Per-keystroke, per-frame and per-composition events are at most `trace`.
- The control produces no interface text. Errors shown to users are localized by `ui` per `EditError` variant (keys are in task 1). Accessible labels may stay in English.
- Before migrating behavior, read the `master` symbols listed for each task with `git -C <main checkout path> show master:<path>`; do not paste TypeScript into Rust.
- At the end of each task `cargo build -p rich-text` must succeed. Between tasks 1 and 11, internal functions and enum variants not yet wired up produce `dead_code` warnings (such as `parse_fragment` before task 10 and table operations before task 11); this is an allowed intermediate state; after tasks 8, 10 and 11 are all merged there must be no warnings left. Never suppress warnings with `allow`.
- Validate with the commands in each task's "Done criteria" and report results and skipped items truthfully.

## 3. Dependency graph and parallelism

### 3.1 Prerequisites (across task sheets)

- **Task 1 of the theme task sheet (scaffolding)**: already merged. It provides `gpui-kit = { version = "=0.12.0", default-features = false, features = ["gpui-pre", "component", "x11"] }`, `theme = { path = "library/theme" }`, `rich-text = { path = "library/rich-text" }` and `tracing` in the root `Cargo.toml`'s `[workspace.dependencies]`, plus the four parsing dependencies `markdown`, `html5ever`, `markup5ever_rcdom` and `unicode-segmentation`, and creates a buildable `library/theme`. Task 1 of this task sheet depends on it.
- **The theme task sheet tasks that provide body and selection tokens**: already merged. That is T3 style tokens, T4 built-in palettes, T7 theme composition and T8 registry in the [theme task sheet](theme.md). They provide `theme::{AppTheme, ResolvedMode, ThemeRegistry, ThemePreference}`, where `AppTheme { mode, style, colors }` implements `gpui_kit::Global` and contains `colors.text.*`, `colors.accent.text`, `colors.accent.subtle`, `colors.state.selected`, `colors.surface.sunken`, `colors.border.default` and `style.font.size_md` (`Pixels`), and `ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)` returns an `AppTheme`. Task 7 of this task sheet depends on it; tasks 2 to 6 and 9 do not depend on theme and can proceed in parallel with the theme task sheet.

### 3.2 Dependency graph

Task 1 → task 2; task 2 → {task 3, task 4, task 5}; {task 3, task 5} → task 6; {task 5, task 6} → task 9; {task 6, theme token tasks} → task 7; task 7 → {task 8, task 10}; {task 4, task 7} → task 11; {task 8, task 9, task 10, task 11} → task 12.

Recommended order and rationale: first do the parts that do not depend on GPUI (block model, write-back, legacy HTML, editing operations, session and undo, search), which carry the lowest risk, can be verified with pure unit tests and can advance alongside the theme task sheet; the GPUI view is built on the stable session interface; input methods, interaction and complex tables each occupy their own file and can proceed in parallel after the view; complex tables come last, following the conclusion of the spec's open question, and until then opening a document containing a legacy HTML table returns `UnsupportedStructure` and the host falls back to the source editor. "Editing operations", "session and undo", "find and replace engine" and "legacy mixed HTML" are each independent tasks, so they parallelize by file ownership and are all tested before GPUI.

### 3.3 Parallel groups

| Wave | Tasks in the same wave | Requires completed |
|---|---|---|
| 1 | Task 1 scaffolding, contracts and shared internal types | Task 1 of the theme task sheet |
| 2 | Task 2 block document model and source ranges | Task 1 |
| 3 | Task 3 Markdown write-back; task 4 legacy mixed HTML; task 5 editing operations | Task 2 |
| 4 | Task 6 editing session | Tasks 3, 5 |
| 5 | Task 7 GPUI editing view; task 9 find and replace engine | Task 7 needs 6 and theme T3, T4, T7, T8; task 9 needs 5, 6 |
| 6 | Task 8 input methods; task 10 links, images, task lists and paste; task 11 complex tables | Task 7 (task 11 also needs task 4) |
| 7 | Task 12 examples, manual acceptance and final acceptance | Tasks 8 to 11 |

### 3.4 File ownership

Task 1 pre-creates every module file and writes all cross-file shared types and function signatures (with stub bodies). After that, each file is modified only by the "Implemented by" task in the table below, and successive modifiers of the same file are always in different waves, so they never edit at the same time.

| Path | Created by | Implemented by (in order) |
|---|---|---|
| `Cargo.lock` | Already exists | Task 1 |
| `library/rich-text/Cargo.toml`, `src/rich_text.rs`, `src/contracts.rs` | Already exist | Task 1 |
| `src/document.rs`, `src/parse.rs` | Task 1 | Task 2 |
| `src/markdown_writer.rs` | Task 1 | Task 3 |
| `src/html.rs` | Task 1 | Task 4 |
| `src/editing.rs` | Task 1 | Task 5 |
| `src/session.rs` | Task 1 | Task 6 |
| `src/search.rs` | Task 1 | Task 9 |
| `src/editor.rs` | Task 1 (stub) | Task 7, then task 10 |
| `src/input.rs` | Task 1 (empty implementation) | Task 8 |
| `src/table.rs`, `src/table_view.rs` | Task 1 | Task 11 |
| `tests/fixtures/readme-mixed-html.md`, `docs-readme.md`, `task-list-and-table.md`, `complex-html-table.md` | Task 2 | Task 2 |
| `tests/fixtures/legacy-tiptap-marks.md` | Task 4 | Task 4 |
| `tests/editor.rs` | Task 7 | Task 7 |
| `tests/ime.rs` | Task 8 | Task 8 |
| `tests/interaction.rs` | Task 10 | Task 10 |
| `tests/table.rs` | Task 11 | Task 11 |
| `examples/editor.rs`, `examples/large_document.rs` | Task 12 | Task 12 |

`Cargo.lock` serial rule: task 1 runs after theme task 1 is merged and serially with the steps of `node-graph` and other modules that update `Cargo.lock`. The party that commits later first merges the already committed lockfile, then runs `cargo build -p rich-text` to resolve this package's dependencies; do not run `cargo update` without `--precise`.

Across modules: this package has no Rust ports that another module must implement. Host integration (saving, source mode switching, link opening, image authorization) is implemented by `ui` per this package's contract and accepted in `ui`; this package's tests use only test windows and event receivers.

Merging: each subagent commits only the paths in its task's "Files" field; the executor of task 12 runs the final acceptance in section 7 and summarizes the results.

## 4. Final file tree

| File | Responsibility |
|---|---|
| `library/rich-text/Cargo.toml` | Package manifest and dependencies |
| `library/rich-text/src/rich_text.rs` | Module declarations and the root re-export of `contracts` |
| `library/rich-text/src/contracts.rs` | Public contract: `EditorEvent`, `EditError`, re-exporting `RichTextEditor` |
| `library/rich-text/src/document.rs` | Internal data types such as blocks, leaves, marks, table grids, positions and selections and their basic operations; reassembles original text by block |
| `library/rich-text/src/parse.rs` | Parses Markdown (GFM) into blocks with source ranges; parses pasted text into block fragments |
| `library/rich-text/src/markdown_writer.rs` | `needs_html` decision, block write-back to Markdown, compact GFM tables, whole-document serialization |
| `library/rich-text/src/html.rs` | Reading and writing paragraph-level legacy Tiptap HTML |
| `library/rich-text/src/editing.rs` | Edit operation planning, transactions, caret movement, selection ranges and selected text |
| `library/rich-text/src/session.rs` | Editing session: undo and redo, input coalescing, composition state, read-only, `edited_source` |
| `library/rich-text/src/search.rs` | Find and replace engine |
| `library/rich-text/src/editor.rs` | The `RichTextEditor` entity: open, render, hit testing, keyboard and mouse, events |
| `library/rich-text/src/input.rs` | `EntityInputHandler` implementation (input methods) |
| `library/rich-text/src/table.rs` | Table placeholder map, legacy HTML table reading and writing, cell selection, Tab navigation, rows and columns, merging and splitting |
| `library/rich-text/src/table_view.rs` | Rendering of tables that require HTML representation (row and column spans) |
| `library/rich-text/tests/editor.rs` | Integration tests of views, selection, read-only and copy |
| `library/rich-text/tests/ime.rs` | Integration tests of the input method protocol |
| `library/rich-text/tests/interaction.rs` | Integration tests of links, images, task lists and paste |
| `library/rich-text/tests/table.rs` | Integration tests of complex tables |
| `library/rich-text/tests/fixtures/*.md` | Round-trip fixtures (see task 2 and task 4) |
| `library/rich-text/examples/editor.rs` | Manual acceptance window: open a file, input methods, high DPI |
| `library/rich-text/examples/large_document.rs` | Performance measurement window for a 100,000-character document and a long table |

## 5. Data flow and architecture

```
ui ──open(source)──▶ parse::parse_document ──▶ SourceDocument
                                                 blocks: [Block{id, gap_before, source, baseline, content}]
                                                 trailing, line_ending
                                                        │
                                                        ▼
                                                 EditSession（selection, UndoHistory<Transaction>, composition, read-only, serialization cache）
  keyboard/mouse（editor.rs）──EditOperation──▶ editing::plan ──Transaction──▶ editing::apply ──▶ markdown_writer::serialize
  input methods（input.rs）──compose / commit──────────────┘                                          │
  tables（table.rs）, search（search.rs）──Transaction──▶ EditSession::apply_planned                │
                                                        │                                       ▼
                                                        ▼                          edited_source() → ui → text::TextSource::encode_edit → app saves
  editor.rs rendering: BlockContent → Kit BlockNode（leaf key）→ gpui list → collect_leaf_geometry → caret, selection decoration, IME bounds
  events: Changed / LinkActivated(href) / ImageRequested → ui
```

Serialization rules: the first output block writes the block gap of the document's first block, and the remaining blocks write their own gaps; original blocks write their original-text slices, and other blocks write the result of `markdown_writer::write_block`; a paragraph block with empty content is not output, together with its gap; `trailing` is written last. When nobody edited anything, all blocks are original blocks and the output is byte-for-byte identical to the input. After an undo restores a block's content to its baseline, the block becomes an original block again and `edited_source` returns to `None`.

## 6. Tasks

### Task 1 Scaffolding, contracts and shared internal types

- **Purpose** Fix the public contract and every cross-file internal signature so later tasks can proceed in parallel by file; confirm the parser dependencies are registered and pin a single GPUI source. Without it, later tasks would conflict on the same file or each invent its own interface.
- **Prerequisites** Task 1 of the theme task sheet (scaffolding) is merged: the root `[workspace.dependencies]` already has `gpui-kit`, `theme`, `rich-text`, `tracing`, `markdown`, `html5ever`, `markup5ever_rcdom` and `unicode-segmentation`.
- **Files**
  - Modify `Cargo.lock`: the increment generated by `cargo build -p rich-text`.
  - Modify `library/rich-text/Cargo.toml`: full content in step 2.
  - Modify `library/rich-text/src/rich_text.rs`: full content in step 3.
  - Modify `library/rich-text/src/contracts.rs`: the public contract.
  - Create `library/rich-text/src/{document,parse,markdown_writer,html,editing,session,search,editor,input,table,table_view}.rs`: type declarations and stub functions.
- **Interfaces**
  - The public contract (`contracts.rs`, consistent with the spec; the derives exist so the host and tests can compare and clone events):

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

    `Display` outputs `unsupported structure`, `invalid edit` and `read only` in order; it is only for logging and debugging, not interface text. Failure to variant mapping: parse failure, non-contiguous source ranges, more leaves than `LEAF_INDEX_LIMIT`, a legacy HTML table that cannot be modeled, a writer that cannot serialize → `UnsupportedStructure`; an invalid position, an offset not on a character boundary, an operation not applicable to the current selection → `InvalidEdit`; a modification while read-only → `ReadOnly`.

  - `RichTextEditor` (`editor.rs`, signatures consistent with the spec; `Focusable` is not in the spec sketch, see open questions):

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

    Stub behavior: `open` returns `Err(EditError::UnsupportedStructure)`; `edited_source` returns `None`; `set_read_only` does nothing; `has_opaque_blocks` returns `false`; `execute` returns `Err(EditError::InvalidEdit)`; the three find methods return `SearchSummary { matches: 0, current: None }` or `Ok(0)`; `provide_image` does nothing; `render` returns `div()`; `focus_handle` returns a clone of the field. Temporarily prefix unused parameters with underscores, and remove the prefix in the task that implements the function.

  - `input.rs`: `impl EntityInputHandler for RichTextEditor`, with all eight required methods as empty implementations (returning `None` or doing nothing), so that installing the input handler in task 7 compiles.

  - `document.rs` (all struct fields below are `pub(crate)`; apart from `BlockId::next` and `leaf_key`, method bodies are stubs):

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

  - `parse.rs`:

    ```rust
    pub(crate) fn parse_document(source: &str) -> Result<SourceDocument, EditError>;
    pub(crate) fn parse_fragment(text: &str) -> Result<Vec<BlockContent>, EditError>;
    ```

  - `markdown_writer.rs`:

    ```rust
    pub(crate) fn needs_html(content: &BlockContent) -> bool;
    pub(crate) fn write_block(content: &BlockContent, line_ending: LineEnding) -> Result<String, EditError>;
    pub(crate) fn serialize(document: &SourceDocument) -> Result<String, EditError>;
    ```

  - `html.rs` (`Handle` is `markup5ever_rcdom::Handle`):

    ```rust
    pub(crate) fn parse_legacy_block(raw: &str) -> Option<BlockContent>;
    pub(crate) fn write_html_block(content: &BlockContent) -> Result<String, EditError>;
    pub(crate) fn parse_fragment_nodes(raw: &str) -> Result<Vec<Handle>, EditError>;
    pub(crate) fn leaf_from_element(element: &Handle) -> Option<Leaf>;
    pub(crate) fn write_leaf_html(leaf: &Leaf) -> String;
    pub(crate) fn escape_text(value: &str) -> String;
    pub(crate) fn escape_attribute(value: &str) -> String;
    ```

  - `editing.rs` (struct fields are `pub(crate)`):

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

  - `session.rs`:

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

    Stubs: `new` returns `Err(EditError::InvalidEdit)`, and the rest return `Unchanged`, `None` or `Err(EditError::InvalidEdit)`.

  - `search.rs`:

    ```rust
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct SearchQuery { pub(crate) text: String, pub(crate) case_sensitive: bool }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct SearchMatch { pub(crate) block: BlockId, pub(crate) leaf: u32, pub(crate) range: std::ops::Range<usize> }
    pub(crate) fn find(document: &SourceDocument, query: &SearchQuery) -> Vec<SearchMatch>;
    pub(crate) fn plan_replace(document: &SourceDocument, selection: &Selection, query: &SearchQuery, matches: &[SearchMatch], replacement: &str) -> Result<Transaction, EditError>;
    ```

  - `table.rs`:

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

  - `table_view.rs` (`RenderContext` is `gpui_kit::base::text::editor_host::RenderContext`):

    ```rust
    pub(crate) fn render_table(grid: &TableGrid, block: BlockId, selected_leaves: &[u32], render_context: &RenderContext, window: &mut Window, cx: &mut App) -> AnyElement;
    ```

    The stub returns `div().into_any_element()`.
- **Steps**
  1. Confirm that the root `Cargo.toml`'s `[workspace.dependencies]` already has the following four lines (provided by T1 of the theme task sheet, with versions matching those in the GPUI Kit 0.12.0 lockfile, adding no new packages). If any line is missing, stop and report to the theme module owner; do not modify the root `Cargo.toml` yourself:

     ```toml
     markdown = { version = "=1.0.0", default-features = false }
     html5ever = "=0.27.0"
     markup5ever_rcdom = "=0.3.0"
     unicode-segmentation = "1.12"
     ```

  2. Write `library/rich-text/Cargo.toml` as:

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

  3. Write `src/rich_text.rs` to declare the private modules `contracts`, `document`, `editing`, `editor`, `html`, `input`, `markdown_writer`, `parse`, `search`, `session`, `table` and `table_view` in order, with `pub use contracts::*;` on the last line.
  4. Write the public contract and the `Display` and `Error` implementations in `contracts.rs`.
  5. Write the types and stubs above in each module file. Implement `BlockId::next` with `static NEXT_BLOCK_ID: AtomicU64 = AtomicU64::new(1)` and `fetch_add(1, Ordering::Relaxed)`; `leaf_key` returns `(block.0 << 20) | u64::from(leaf)`. `Leaf::len`, `Leaf::is_empty`, `Selection::caret` and `Selection::is_collapsed` may be given real implementations directly, and the rest are stubs: methods returning `Result` return `Err(EditError::InvalidEdit)` (`parse_table_html`, `write_table_html` and `write_html_block` return `Err(EditError::UnsupportedStructure)`), methods returning `Option` return `None`, methods returning `Vec` return an empty collection, and methods returning `bool` return `false`.
  6. Run `cargo build -p rich-text` and confirm that only the dependency list of the `rich-text` package changed in `Cargo.lock`: `git diff Cargo.lock` must show no new `[[package]]` entry and no version number change. If it does, revert and check whether the version requirements match those pinned by the Kit.
  7. Hand the following i18n key table to the `ui` task sheet (this task does not modify `ui` files).
- **Code sketch** How `Display` is written:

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
- **Cautions and pitfalls**
  - The Kit depends on `gpui-pre =0.3.15` under the name `gpui`; this package writes only `gpui-kit`. `use gpui_kit::*` brings in GPUI's `test` macro when `test-support` is enabled and shadows Rust's `#[test]`, so all files import the needed types explicitly.
  - `Point::offset` in the `markdown` package 1.0.0 is a byte offset (the Kit's `gpui-base` uses it as `source.get(start.offset..end.offset)`); the tests in task 2 verify this.
  - `html5ever 0.27` and `markup5ever_rcdom 0.3` are the versions the Kit already uses to render HTML; writing other versions would create duplicate packages.
  - The `Display` match in the stub has no `_` arm; `#[non_exhaustive]` only affects other crates.
- **Logging and i18n**
  - No logging: this task only has declarations and stubs.
  - i18n: keys handed to `ui` (format as in [ui localization](../../architecture/modules/ui.md#localization)). `master` has no `resources/i18n/` directory; the legacy dictionaries are at `master:packages/i18n/src/locales/{en,zhCn}.json` and `master:packages/nodes/textNode/i18n/{en,zhCn}.json`.

    | Key | en | zh-CN | Legacy key |
    |---|---|---|---|
    | `error.rich_text.unsupported_structure` | This document contains content that rich text cannot edit faithfully. Switch to source to keep editing. | 文档包含富文本无法忠实编辑的内容，请切换到原文继续编辑。 | Related: textNode `编辑器加载失败，可切换原文继续编辑` (different semantics, text not reused) |
    | `error.rich_text.invalid_edit` | Failed to update text | 正文更新失败 | Reuses textNode `正文更新失败` |
    | `error.rich_text.read_only` | This document is read-only. | 文档为只读。 | None |

    In the current public interface only `open`'s `UnsupportedStructure` reaches the host; the other two keys are enabled after the host command interface is fixed (see open questions).
- **Tests** No new tests. Run the build and dependency tree checks.
- **Done criteria**
  - `cargo build -p rich-text` succeeds (`dead_code` warnings are allowed).
  - `cargo tree -p rich-text -e normal -d --locked | grep -E '^(gpui|markdown|html5ever|markup5ever)'` produces no output.
  - `cargo tree -p rich-text -e normal -i gpui-pre --locked` prints only one tree rooted at `gpui-pre v0.3.15`.
  - `git diff --stat Cargo.lock` shows only a few added lines in `Cargo.lock`, and `git diff Cargo.lock | grep '^+name'` produces no output.

### Task 2 Block document model and source ranges

- **Purpose** Parse original text into top-level blocks with source ranges, so unedited blocks can be written back byte for byte. This is the basis of "identical bytes when nobody edits" and "changing one place leaves other blocks unchanged"; it does not depend on GPUI.
- **Prerequisites** The `document.rs` and `parse.rs` declarations from task 1, and the `html::parse_legacy_block` and `table::parse_table_html` stubs.
- **Files**
  - Modify `library/rich-text/src/document.rs`: implement every method declared by task 1, adding `#[cfg(test)] mod tests` at the end.
  - Modify `library/rich-text/src/parse.rs`: implement `parse_document` and `parse_fragment`, adding `#[cfg(test)] mod tests` at the end.
  - Create `library/rich-text/tests/fixtures/readme-mixed-html.md`: a byte-for-byte copy of `master:README.md`. It contains an HTML layout table wrapped in `<div align="center">`, a badge paragraph in `<p align="center">`, `<details>`, two GFM tables, relative images under `./docs/images/...` and remote badge images. This is the public project home page, contains no secrets or personal data, and is copied unmodified.
  - Create `library/rich-text/tests/fixtures/docs-readme.md`: a byte-for-byte copy of `master:docs/readme.md` (GFM tables, relative links, a `text` code block; the sample specified by the [text spec](../../architecture/modules/text.md#acceptance-and-tests)). Copied unmodified.
  - Create `library/rich-text/tests/fixtures/task-list-and-table.md`: a byte-for-byte copy of `master:packages/skills/workflow/references/methods/assetDesign.md` (the GFM table starting at lines 29–37 and the task list at lines 160–164). Copied unmodified.
  - Create `library/rich-text/tests/fixtures/complex-html-table.md`: a legacy complex table sample built from `master`'s `serializeBlocks` output, with content in the code sketch below. `master` has no real Markdown document with `rowspan` (`git grep -l rowspan master -- '*.md'` returns nothing), so it is constructed per the `needsHtml` decision conditions and the `renderHTML` shape of the Tiptap table extension: the whole table on one line, cells with `colspan`/`rowspan`, including row spans, column spans, a two-paragraph cell and a `<th>` in row 4; it is followed by an attachment image path in the form produced by `queueImages`.
- **Interfaces** Implement the `document.rs` and `parse.rs` signatures from task 1 with the following behavior.
  - `Leaf::plain(text)`: plain text after removing `U+FFFC`, with no marks and no images.
  - `Leaf::marks_at(offset)`: return the marks covering the character at `offset - 1`; when `offset == 0`, return the marks covering the first character but excluding `Link` and `Code`.
  - `Leaf::slice(range)`: return `InvalidEdit` when the range is out of bounds or not on character boundaries; the resulting mark ranges are shifted to start at 0, `atoms` keeps only the entries for `U+FFFC` inside the range, and `align` is carried over.
  - `Leaf::splice(range, insert)`: replace `range` with `insert`; delete the `atoms` entries for removed `U+FFFC` characters in order and insert `insert.atoms`; shift the marks after it; finally normalize marks (sort by start, merge marks of the same kind that are adjacent or overlapping, drop empty ranges). Return `InvalidEdit` on validation failure without modifying itself.
  - `Leaf::set_mark(range, mark, enabled)`: add or remove the mark within the range; when adding `Superscript`, first remove `Subscript` over the same range and vice versa (consistent with the `master` toolbar's `unsetSubscript().toggleSuperscript()`).
  - `BlockContent::leaves()`: list leaves in document order: paragraphs, headings and code blocks each have one; quotes and list items recurse; tables go row by row and paragraphs within a cell in order; `ThematicBreak` and `Opaque` have no leaves. `leaf_mut(index)` uses the same order.
  - `Block::new` allocates a new `BlockId` with `source` and `baseline` set to `None`. `with_content` keeps `id`, `gap_before`, `source` and `baseline` and replaces only the content. `is_pristine` is true when `source.is_some()` and `baseline` equals `content`.
  - `SourceDocument::compare` compares block indices first, then leaf number and offset; `ordered` returns `(start, end)`; an invalid position on either side returns `None`.
  - `replace_blocks(at, remove, insert)`: out of bounds returns `InvalidEdit`; return the removed blocks. If the replacement happens at index 0 and the insert is non-empty, the new first block takes over the original first block's `gap_before`, and the gap of the retained original first block (if still in the document) becomes two line breaks (per `line_ending`).
  - `reassemble(write_edited)`: concatenate per the serialization rules in section 5; an original block writes `original[source]`, otherwise `write_edited` is called; an empty `Paragraph` block (empty leaf and no image) is not output, together with its gap; with no blocks, output only `trailing`.
  - `has_legacy_table`: true when any block is `Opaque` with reason `LegacyTable`.
  - `ensure_editable_leaf`: when the document has no leaf at all, append an empty `Paragraph` block at the end (per the previous rule it does not take part in output).
  - `parse_document(source)`: return the block sequence; each block's `source` is the byte range of that top-level node and `baseline` is the parsed content; `trailing` is the original text after the last block; `line_ending` is `CrLf` when the original text contains `\r\n`, otherwise `Lf`. `\r\n` inside leaf text is normalized to `\n`.
  - `parse_fragment(text)`: parse pasted text into a content list with the same mapping, discarding source ranges.
- **Steps**
  1. Read `captureSourceBlocks`, `mergeSourceBlocks` and `joinSourceBlocks` in `master:packages/ext/md/src/markdownContent.ts`, and `parseMarkdownContent` in `master:packages/ext/md/src/markdownExtensions.ts`. Keep: preserving original text per top-level block and the whitespace between blocks, keeping link definitions with the adjacent whitespace, original image `src`, and the checked semantics of the legacy `taskItem`. Discard: the `marked` lexer and the alignment heuristic that "compares text after stripping markers" (this implementation uses source ranges directly and needs no alignment), DOMPurify and the DOM. Intentional change: `master` normalizes `\r\n` to `\n` first and then joins by block; this implementation slices the original text directly for original blocks, preserving CRLF as-is.
  2. Implement the methods of `Leaf`, `BlockContent`, `Block`, `Selection` and `SourceDocument` in `document.rs`.
  3. Parse in `parse.rs` with `markdown::to_mdast(source, &options)`, where `options` is `ParseOptions { constructs: Constructs { frontmatter: true, ..Constructs::gfm() }, ..ParseOptions::gfm() }`; when it returns `Err`, produce `UnsupportedStructure`.
  4. In `parse.rs`, first collect all `Definition` nodes (by lowercased `identifier`) for reference-style links and image resolution; then process the direct children of the root node one by one: take the start and end `offset` of `position`; the original text between the previous block's end and this block's start becomes this block's `gap_before` (for the first block it is the leading text); return `UnsupportedStructure` when the start is less than the previous block's end or the slice is not on character boundaries.
  5. Map nodes per the table below; when any nested node falls into "opaque", the whole top-level block becomes `Opaque`, with `raw` being that block's original-text slice and the reason being the first one encountered.

     | mdast node | Result |
     |---|---|
     | `Paragraph` | `Paragraph(Leaf)` |
     | `Heading { depth }` | `Heading { level: depth, text }` |
     | `Code { lang, meta, value }` | `CodeBlock`: `info` is `lang` and `meta` joined by a space; `fence` is the run of `` ` `` or `~` at the start of the first line of the source slice, and `None` for indented code blocks; `text` is `value` |
     | `Blockquote` | `Quote(children)` |
     | `List { ordered, start, spread }` | `List`: `start` defaults to 1; `marker` is the first non-whitespace character of the first list item's source slice (`-`, `*` or `+` for unordered; `.` or `)` after the number for ordered) |
     | `ListItem { checked }` | `ListItem { checked, children }` |
     | `Table { align }` | `Table(TableGrid)`: cells in row 0 have `header: true` and the rest `false`; all spans are 1; one paragraph per cell; a cell's `align` equals the column alignment |
     | `ThematicBreak` | `ThematicBreak` |
     | `Html` (block level) starting with `<table` (case-insensitive) after removing leading whitespace | `table::parse_table_html(value)`; `Table` on success, opaque (`LegacyTable`) on failure |
     | `Html` (block level), others | `html::parse_legacy_block(value)`; `Some` uses its result, `None` is opaque (`RawHtml`) |
     | `Yaml`, `Toml` | Opaque (`FrontMatter`) |
     | `Definition` | Opaque (`Definition`) |
     | `FootnoteDefinition` | Opaque (`Footnote`) |
     | Other block nodes | Opaque (`Unsupported`) |
     | Inline `Text` | Append the text |
     | `Emphasis`, `Strong`, `Delete`, `InlineCode` | `Italic`, `Bold`, `Strike`, `Code` marks (`InlineCode`'s text is its `value`) |
     | `Link`, `LinkReference` | `Link { href, title }` mark; opaque (`Unsupported`) when the reference definition is not found |
     | `Image`, `ImageReference` | Append `U+FFFC` and an `Atom` (`src` is the raw `url`, width and height are `None`) |
     | `Break` | Append `\n` |
     | Inline `Html` | Opaque (`InlineHtml`) |
     | Other inline nodes | Opaque (`Unsupported`) |

  6. Count leaves in `parse.rs` and return `UnsupportedStructure` when any block exceeds `LEAF_INDEX_LIMIT`.
  7. Copy the three real fixtures with `git -C <main checkout path> show master:<path> > <fixture path>` and write the constructed fixture per the code sketch.
- **Code sketch** Full content of `complex-html-table.md` (7 lines in total, ending with a newline; the table is the entire 5th line):

  ```markdown
  # 镜头清单

  下表来自旧版富文本编辑器保存的文档。

  <table style="min-width: 75px"><colgroup><col style="min-width: 25px"><col style="min-width: 25px"><col style="min-width: 25px"></colgroup><tbody><tr><th colspan="1" rowspan="1"><p>镜号</p></th><th colspan="2" rowspan="1"><p>画面与机位</p></th></tr><tr><td colspan="1" rowspan="2"><p>1</p></td><td colspan="1" rowspan="1"><p>远景</p><p>人物入画</p></td><td colspan="1" rowspan="1"><p>固定</p></td></tr><tr><td colspan="1" rowspan="1"><p>近景</p></td><td colspan="1" rowspan="1"><p><u>推</u></p></td></tr><tr><th colspan="1" rowspan="1"><p>合计</p></th><td colspan="2" rowspan="1"><p>2 个镜头</p></td></tr></tbody></table>

  ![示意图](../assets/documentAttachments/3f2a9c1e-5b7d-4e8a-9c0f-1a2b3c4d5e6f.png)
  ```
- **Cautions and pitfalls**
  - Take ranges only from the direct children of the root node; nested node positions are used only to read text and never split blocks.
  - The first character of a `ListItem` source slice may be an indentation space; skip whitespace before reading the marker character.
  - Fixtures must be byte copies: use `git show` redirection rather than saving from an editor; on a Windows checkout confirm there is no newline conversion (the CRLF case is produced in tests by replacing newlines in the LF fixture).
  - Do not feed HTML block content into Markdown inline parsing; the `value` of a block-level `Html` node goes as-is to the `html` or `table` module.
  - When this task completes, `html::parse_legacy_block` and `table::parse_table_html` are still stubs, so the table in `complex-html-table.md` is an opaque `LegacyTable` block; tests are written accordingly, and this still holds after tasks 4 and 11 are merged (see the assertion scope of each test).
- **Logging and i18n**
  - At the end of `parse_document`, log `tracing::debug!(blocks, opaque_blocks, bytes, duration_ms, "rich text parsed")`; when returning `UnsupportedStructure`, log `tracing::debug!(reason, "rich text parse refused")`, where `reason` is `"parse_failed"`, `"overlapping_blocks"` or `"leaf_limit"`. Do not log text.
  - No i18n: error variants reuse task 1's keys.
- **Tests** (`mod tests` in `parse.rs` and `document.rs`; fixtures use `include_str!("../tests/fixtures/<name>.md")`)
  - `unedited_fixtures_reassemble_to_identical_bytes`: for the four fixtures, the variant of `docs-readme.md` with `\n` replaced by `\r\n`, the empty string, whitespace only, and text starting with `U+FEFF`, the result of `reassemble` is byte-for-byte identical to the input (the closure returns `Err`, proving no block needs the writer).
  - `block_ranges_cover_source_in_order`: each fixture's blocks have increasing, non-overlapping `source` ranges, and gaps plus slices plus `trailing` equal the original text; slices containing Chinese are on character boundaries.
  - `raw_html_blocks_are_opaque`: the `<div align="center">` and `<p align="center">` blocks in `readme-mixed-html.md` are `RawHtml` opaque blocks.
  - `legacy_table_block_is_opaque_until_table_parser_accepts_it`: the 3rd block of `complex-html-table.md` is `Opaque(LegacyTable)` or `Table`, and the image `Atom::src` of the 4th block equals `../assets/documentAttachments/3f2a9c1e-5b7d-4e8a-9c0f-1a2b3c4d5e6f.png`.
  - `gfm_table_becomes_grid`: the first table of `task-list-and-table.md` is a `Table`, the first row is entirely headers, and the column count matches the source.
  - `task_items_keep_checked_state`: the task list items of the same fixture have `checked == Some(false)`.
  - `front_matter_definitions_and_inline_html_are_opaque`: the inline text `"---\ntitle: a\n---\n\n[x]: https://example.com\n\n文字 <u>下</u>\n"` yields `FrontMatter`, `Definition` and `InlineHtml` in order.
  - `line_ending_is_detected`: `CrLf` when the text contains `\r\n`, otherwise `Lf`.
  - `leaf_splice_keeps_marks_and_atoms`, `leaf_slice_rejects_non_char_boundaries`, `set_mark_keeps_super_and_subscript_exclusive`: basic `Leaf` operations.
  - `replace_blocks_moves_leading_gap_to_new_first_block`.
- **Done criteria** `cargo test -p rich-text --lib -- parse::tests document::tests` reports 12 passed, 0 failed; `cargo build -p rich-text` succeeds.

### Task 3 Markdown write-back and structure decisions

- **Purpose** Write modified blocks back as compact, re-parsable Markdown, and decide per the legacy rules which blocks must be written as HTML. Without it, edits cannot be saved.
- **Prerequisites** Task 2's data type methods and `parse_document`; task 1's `html::write_html_block` stub.
- **Files** Modify `library/rich-text/src/markdown_writer.rs`: implement the three functions, adding `#[cfg(test)] mod tests` at the end.
- **Interfaces** Implement task 1's signatures:
  - `needs_html(content)`: port `master`'s `needsHtml`. A table is true when any of the following holds: any row's cell count differs from the first row's; the first row has a non-header cell or another row has a header cell; any cell has a span greater than 1, has `col_widths`, has a paragraph count other than 1, or has alignment differing from the cell in the same column of the first row; any cell or column alignment is `Justify`; a cell leaf contains `\n`. True when any leaf `align` is `Center`, `Right` or `Justify`, or contains an `Underline`, `Highlight`, `Superscript` or `Subscript` mark. Recurse into quotes and lists.
  - `write_block(content, line_ending)`: when `needs_html` is true, return `html::write_html_block(content)`; otherwise write Markdown (rules in step 2), and finally, if `line_ending` is `CrLf`, replace `\n` with `\r\n`. `Opaque` returns `raw` as-is.
  - `serialize(document)`: `document.reassemble(|content| write_block(content, document.line_ending))`.
- **Steps**
  1. Read `needsHtml`, `compactTable` and `serializeBlocks` in `master:packages/ext/md/src/markdownExtensions.ts`, and `serializeMarkdown` in `master:packages/nodes/textNode/src/markdownExtensions.ts`. Keep: all conditions of `needsHtml`, compact tables, per-block write-back. Intentional change: the `master` text node rewrites the whole document with `serializeMarkdown`; this control rewrites only modified blocks for both documents and text nodes, because the spec requires preserving unmodified original text.
  2. Implement the write-out rules in `markdown_writer.rs`:

     | Content | Written as |
     |---|---|
     | Paragraph | Inline content |
     | Heading | `#` × level + space + inline content |
     | Code block | The fence is the original `fence`; when it is `None` or the body contains a line of the same character of that length, use a backtick fence one longer than the longest backtick run in the body and at least 3; format is fence + `info` + `\n` + body + `\n` + fence |
     | Quote | Child blocks joined with `\n\n`, each line prefixed with `> `, and an empty line written as `>` |
     | List | Each item: marker + space + (`[ ] ` or `[x] ` when `checked` is `Some`) + the first child block; later child blocks and continuation lines are indented by "marker width + 1" spaces; when `spread` is true, blank lines separate items and child blocks within an item, otherwise single newlines are used. The unordered marker is `marker`, and ordered items use `start + index` followed by `marker` |
     | Table | Compact GFM: each row `"| " + cells.join(" | ") + " |"`; row 2 is the delimiter row, writing `---`, `:---`, `:---:` and `---:` for no, left, center and right column alignment respectively; an empty cell is written `| |`; a `|` inside a cell is written `\|` |
     | Thematic break | `---` |
     | Opaque block | `raw` |

     Inline rules: marks are written from outside in the nesting order `Link`, `Bold` (`**`), `Italic` (`*`), `Strike` (`~~`), `Code`; `Code` is wrapped in backticks one more than the longest run in the content, with a space on each side when the content starts or ends with a backtick; links are written `[text](href)`, or `[text](href "title")` when a `title` exists; images are written `![alt](src)` or with a title; when `href` or `src` contains spaces, `(`, `)`, `<` or `>`, it is written as `<...>` with `<` and `>` escaped as `\<` and `\>`; a newline in an address or title is written `%0A` and a carriage return `%0D`, with no other percent-encoding. In non-code text, prefix `\`, `` ` ``, `*`, `_`, `~`, `[`, `]` and `<` with `\`; prefix a `#`, `>`, `-`, `+` or `=` at the start of a leaf, and a leading form of "a number followed by `.` or `)`", with `\`; write `\n` (hard break) as `\` + newline, with continuation lines indented per the enclosing list or quote.
  3. Implement `serialize` in `markdown_writer.rs`.
- **Cautions and pitfalls**
  - The writer serves only modified blocks; never rewrite original blocks "for format consistency".
  - Ordered list numbers increment from `start`; do not reuse the original number of each item in the source.
  - Written Markdown must be readable back by `parse::parse_fragment` as the same content (the test `written_blocks_reparse_to_same_content` guarantees this).
  - CRLF replacement applies only to writer output and the gaps of new blocks, never to original block slices.
- **Logging and i18n** No logging: pure functions with no state change, and failures are logged by the caller (task 6). No i18n: errors reuse task 1's variants.
- **Tests** (`mod tests` in `markdown_writer.rs`)
  - `editing_one_paragraph_keeps_other_blocks_byte_identical`: for `complex-html-table.md` and `readme-mixed-html.md`, replace the first `Paragraph` block with new text via `with_content` and then `serialize`; in the result, every other block's original slice and gap appears as-is in the original order, and the complex table line and the image path line are identical to the original.
  - `gfm_table_writes_compact_rows`: a three-column, two-row table with a centered column and an empty cell is written as the exact expected string.
  - `inline_marks_write_markdown`: bold, italic, strikethrough, inline code (including backticks), a link with a title, and an image with a path containing spaces.
  - `markdown_special_characters_are_escaped`: `# `, `1. ` and `- ` at the start of a leaf and `*_[]` in the body are escaped.
  - `code_block_fence_grows_past_content`, `lists_keep_marker_start_and_task_state`, `crlf_documents_write_crlf_in_edited_blocks`.
  - `needs_html_matches_legacy_rules`: covers the table conditions listed in step 1, the four marks and the three alignments one by one.
  - `written_blocks_reparse_to_same_content`: for every non-opaque block in the four fixtures, after `write_block`, `parse_fragment` reads it back with content equal to the original (blocks where `needs_html` is true are skipped and covered by tasks 4 and 11).
- **Done criteria** `cargo test -p rich-text --lib markdown_writer::tests` reports 11 passed; `cargo build -p rich-text` succeeds.

### Task 4 Legacy mixed HTML blocks

- **Purpose** Blocks with underline, highlight, superscript, subscript or alignment in legacy Tiptap documents are saved as single-line HTML; this task makes those blocks readable and editable and writes them back in the legacy format. Without it, such blocks could only be read-only opaque blocks.
- **Prerequisites** Task 2's data type methods; task 1's `table::write_table_html` stub.
- **Files**
  - Modify `library/rich-text/src/html.rs`: implement task 1's seven functions, adding `#[cfg(test)] mod tests` at the end.
  - Create `library/rich-text/tests/fixtures/legacy-tiptap-marks.md`: constructed from `serializeBlocks` output (there is no real sample of this kind in `master`), with full content in the code sketch.
- **Interfaces** Implement task 1's signatures:
  - `parse_fragment_nodes(raw)`: parse with `html5ever::parse_fragment(RcDom::default(), ParseOpts::default(), QualName::new(None, ns!(html), local_name!("body")), Vec::new()).one(raw)` and return the child nodes under the fragment root `html` element (dropping text nodes that contain only whitespace).
  - `parse_legacy_block(raw)`: when the fragment contains exactly one element, that element is one of `p`, `h1`–`h6`, `ul`, `ol`, `blockquote`, `pre` or `hr`, and the whole subtree contains only whitelisted tags and attributes, return the corresponding `BlockContent`; otherwise `None`. Whitelist: inline `strong`/`b`→`Bold`, `em`/`i`→`Italic`, `s`/`del`/`strike`→`Strike`, `code`→`Code`, `u`→`Underline`, `mark`→`Highlight`, `sup`→`Superscript`, `sub`→`Subscript`, `a` (`href`, `title`, `target`, `rel`)→`Link`, `img` (`src`, `alt`, `title`, `width`, `height`)→`Atom`, `br`→`\n`; block-level `p` and `h1`–`h6` accept only `style`, and only `text-align: left|center|right|justify` within it; `ul` accepts `data-type="taskList"`; `ol` accepts `start`; `li` accepts `data-type="taskItem"` and `data-checked`, and the `label`, `input[type=checkbox]` and `span` in a task item are used only to read the checked state and then dropped, with content taken from the following `div`; `pre` must contain exactly one `code`, and `code` accepts only `class="language-<name>"`; `&#10;` in text is restored to `\n` by the parser.
  - `leaf_from_element(element)`: convert an element's child nodes into a leaf (reused for table cell paragraphs), returning `None` on content outside the whitelist.
  - `write_html_block(content)`: write single-line HTML with the same element and attribute names as Tiptap: `<p>` (`<p style="text-align: center">` when aligned), `<h2>`, `<strong>`, `<em>`, `<s>`, `<code>`, `<u>`, `<mark>`, `<sup>`, `<sub>`, `<a target="_blank" rel="noopener noreferrer nofollow" href="...">`, `<img src="..." alt="..." title="...">`, `<br>`, `<ul>`, `<ol start="3">` (omitted when `start` is 1), `<li><p>...</p></li>`, task lists `<ul data-type="taskList"><li data-checked="true" data-type="taskItem"><label><input type="checkbox" checked="checked"><span></span></label><div><p>...</p></div></li></ul>`, `<blockquote>`, `<pre><code class="language-x">...</code></pre>`, `<hr>`. `Table` delegates to `table::write_table_html`. Finally, replace all `\n` in the output with `&#10;`.
  - `write_leaf_html(leaf)`: write only the leaf's inline HTML (without the enclosing `<p>`).
  - `escape_text`: `&`→`&amp;`, `<`→`&lt;`, `>`→`&gt;`; `escape_attribute` additionally turns `"` into `&quot;`.
- **Steps**
  1. Read `parseMarkdownContent` in `master:packages/ext/md/src/markdownExtensions.ts` (the normalization of `pre`, `taskItem` and `taskList`) and `serializeBlocks` (`replaceAll("\n", "&#10;")`), and `markdownDom` in `master:packages/ext/md/src/markdownContent.ts` (keeping only the `text-align` style and restoring multi-byte percent sequences). Keep: readable structures, the checked state, alignment, single-line write-out and `&#10;`. Discard: DOMPurify and the runtime rewriting of `rel`/`target` (kept only as written attributes).
  2. Implement parsing and whitelist checks in `html.rs`.
  3. Implement write-out and escaping in `html.rs`.
  4. Write the fixture.
- **Code sketch** Full content of `legacy-tiptap-marks.md` (ending with a newline):

  ```markdown
  # 旧版富文本样本

  <p style="text-align: center">居中段落</p>

  <p>这是<u>下划线</u>、<mark>高亮</mark>、x<sup>2</sup> 与 H<sub>2</sub>O。</p>

  <ul data-type="taskList"><li data-checked="true" data-type="taskItem"><label><input type="checkbox" checked="checked"><span></span></label><div><p><u>已完成</u></p></div></li><li data-checked="false" data-type="taskItem"><label><input type="checkbox"><span></span></label><div><p>未完成</p></div></li></ul>

  <div class="note">保持原样的 HTML</div>

  普通 Markdown 段落。
  ```
- **Cautions and pitfalls**
  - `html5ever 0.27`'s `parse_fragment` has four parameters (see `~/.cargo/registry/src/*/html5ever-0.27.0/src/driver.rs`); `.one()` requires importing `html5ever::tendril::TendrilSink`.
  - Fragment parsing fills in missing end tags, so whitelist checks must run on the parsed tree rather than by regex matching the original text.
  - Any tag or attribute outside the whitelist (such as `class`, other declarations in `style`, or `script`) keeps the whole block opaque, and unknown content is never dropped.
  - Written HTML serves only modified blocks; attribute order and details such as Tiptap's `min-width` style need not be byte-identical, but `master`'s `parseMarkdownContent` must be able to read it back (the same element and attribute names suffice).
- **Logging and i18n** No logging: pure functions, with structural degradation reflected in task 2's `opaque_blocks` count. No i18n.
- **Tests** (`mod tests` in `html.rs`)
  - `legacy_paragraph_html_is_editable`: the fixture's 3rd block parses as a paragraph with marks `Underline`, `Highlight`, `Superscript`, `Subscript` in order.
  - `centered_paragraph_keeps_alignment`: the 2nd block has `align == Some(Center)`.
  - `legacy_task_list_html_is_editable`: the 4th block is a two-item task list with checked states `true` and `false`.
  - `unknown_tags_or_attributes_stay_opaque`: `<div class="note">`, `<p style="color: red">` and `<p><script>x</script></p>` all return `None`.
  - `html_block_writes_single_line_with_escaped_newlines`: content with a hard break and a code block is written without `\n` and contains `&#10;`.
  - `written_html_reparses_to_same_content`: blocks 2–4, once written, are read back with `parse_legacy_block` to the same content.
  - `text_and_attributes_are_escaped`: the escaped results of the text `a<b&c` and the link `x"y` are exactly equal to the expected values.
- **Done criteria** `cargo test -p rich-text --lib html::tests` reports 7 passed; `cargo build -p rich-text` succeeds.

### Task 5 Editing operations

- **Purpose** Turn keyboard, input method and paste intent into reversible transactions, and provide caret movement and selection computation. It does not depend on GPUI, so the editing semantics can be fully pinned down by unit tests.
- **Prerequisites** Task 2's data type methods and `parse_document` (for tests).
- **Files** Modify `library/rich-text/src/editing.rs`: implement task 1's signatures, adding `#[cfg(test)] mod tests` at the end.
- **Interfaces** Implement task 1's signatures:
  - `plan(document, selection, stored_marks, operation)`: validate the selection (an invalid one returns `InvalidEdit`), clone the affected top-level blocks and modify them, and return the transaction; `at` is the index of the first affected block, `removed` the original blocks and `inserted` the new blocks (modified blocks keep their identity via `with_content`, newly created blocks use `Block::new` with a gap of two newlines), and `selection_after` is the caret after the operation. Does not modify `document`.
  - `apply(document, transaction, forward)`: when `forward`, check that the IDs of `document.blocks[at..]` match `removed`, then replace with `inserted`; in reverse, check that they match `inserted` and replace back with `removed`. Mismatched IDs return `InvalidEdit`.
  - `move_position(document, position, direction, granularity)`: `Grapheme` moves by grapheme cluster using `unicode_segmentation`, `Word` moves one word using `split_word_bound_indices` after skipping whitespace, `Leaf` moves to the start or end of the current leaf, and `Document` moves to the start or end of the document; reaching a leaf boundary enters the adjacent leaf (skipping blocks with no leaves).
  - `word_selection(document, position)`: select the word at the caret (double click).
  - `selection_ranges(document, selection)`: list the selected byte ranges by leaf, for the view to draw the selection.
  - `selected_text(document, selection)`: the selected plain text; leaves within one block are joined with `\n` and blocks with `\n\n`, and the image `U+FFFC` is removed.
- **Steps**
  1. Read `formatTools`, `listTools`, `blockTools`, `scriptTools`, `alignmentTools` and `setTextStyle` in `master:packages/ext/md/src/index.vue`, and `run` in `master:packages/nodes/textNode/src/markdownEditor.vue`. Keep: headings 1–6 and body switching, three list kinds, quotes, code blocks, six inline marks, mutual exclusion of superscript and subscript, and four alignments. Discard: Tiptap command chains.
  2. Implement each operation in `editing.rs` with the following semantics ("selection" means a non-collapsed selection, which is first handled as "delete the selection" before the following action, still as one transaction):

     | Operation | Semantics |
     |---|---|
     | `InsertText(t)` | Drop `U+FFFC`; insert as-is inside a code block; in other leaves each `\n` is equivalent to one `SplitBlock`. Marks of inserted text: use `stored_marks` when it is `Some`, otherwise use `marks_at(caret)` |
     | Delete selection | Within one leaf, delete the range; across leaves, keep the prefix of the start leaf and the suffix of the end leaf and merge them into the start leaf, deleting all leaves and blocks in between; when start and end are in different cells of the same table, clear the text of the cells covered by the rectangular cell selection per that rectangle without merging |
     | `Delete(direction, granularity)` | With a collapsed selection, delete the range obtained from `move_position`; backward deletion at the start of a leaf: when the leaf number is greater than 0 and the current block is not a table, merge the current leaf into the end of the previous leaf in the same block (this merges the second paragraph of a list item and quoted sub-paragraphs); at the start of a list item's first paragraph, first lift the item to a paragraph; when the previous block is an opaque block or a thematic break, delete that block; when the previous block has leaves and is not a table, merge the current leaf into the end of the previous leaf; when the previous block is a table, only move the caret to the end of the last cell (no transaction; return `InvalidEdit` so the session moves the caret instead). Backward deletion inside a table only moves the caret: at the start of a leaf, move to the end of the previous leaf, and from the first leaf, to the end of the last leaf of the previous block. Forward deletion at the end of a leaf works the same way: merge into the next leaf within the same block; inside a table only move the caret to the start of the next leaf, and from the last leaf to the start of the first leaf of the next block |
     | `SplitBlock` | A paragraph or heading splits into two blocks at the caret (the heading's second half becomes a paragraph); a list item splits into two items, and an empty item pressed again becomes the paragraph after the list; a code block inserts `\n`; inside a table cell a new paragraph is added to the cell |
     | `InsertHardBreak` | Insert `\n` (a hard break outside code blocks) |
     | `ToggleMark(m)` | Remove if every character in the selection already has `m`, otherwise add; `Link` returns `InvalidEdit` (link editing awaits the host interface); a collapsed selection returns `InvalidEdit` (the session switches `stored_marks` instead) |
     | `SetBlockType` | Change the top-level paragraph, heading or code block at the caret to the target type, keeping the text; marks are dropped when converting out of a code block |
     | `ToggleQuote`, `ToggleList(t)` | Wrap or unwrap the contiguous top-level blocks covered by the selection in a quote or list; items of a `Task` list get `checked = Some(false)` |
     | `SetAlign(a)` | Set `align` on the leaves covered by the selection; `Some(Left)` counts as `None` |
     | `ToggleTask { block, leaf }` | Flip `checked` of the list item containing that leaf; return `InvalidEdit` when the item is not a task item |
     | `InsertFragment(blocks)` | With only one paragraph, insert inline (keeping its marks and images); otherwise split the current block at the caret and insert the fragment as new blocks in between; when the caret is inside a code block, insert only the plain text of the fragment |
     | `ReplaceRange { .. }` | Replace the byte range of the given leaf with text, with marks from `marks_at` at the start of the range |
  3. Implement movement, selection ranges and selected text in `editing.rs`.
- **Cautions and pitfalls**
  - All offsets are UTF-8 byte offsets and must fall on character boundaries; grapheme cluster movement must not split emoji modifiers or combining marks.
  - Leaf numbers change after merges and splits; `selection_after` must recompute leaf numbers from the new block content.
  - The plan function must not modify the document; all failures happen on the clone, and the document and selection are unchanged when an error is returned.
  - New blocks use a gap of two newlines (`\r\n\r\n` for `LineEnding::CrLf`).
- **Logging and i18n** No logging: pure functions, and transaction commit logging is in task 6. No i18n.
- **Tests** (`mod tests` in `editing.rs`, constructing inline documents with `parse_document`)
  - `typing_inherits_marks_except_link_and_code_end`, `stored_marks_apply_to_inserted_text`
  - `backspace_deletes_whole_grapheme_cluster` (family emoji and combining phonetic marks)
  - `enter_splits_paragraph_heading_and_list_item`, `enter_in_empty_list_item_lifts_to_paragraph`, `enter_in_code_block_inserts_newline`
  - `backspace_at_block_start_merges_with_previous_text_block`, `backspace_after_opaque_block_removes_it`
  - `cross_block_selection_delete_merges_endpoints`
  - `toggle_mark_on_selection`, `superscript_and_subscript_are_exclusive`
  - `set_heading_and_toggle_lists_and_quote`, `toggle_task_flips_checked`
  - `insert_fragment_inline_and_multi_block`
  - `transaction_apply_and_reverse_restore_blocks`, `apply_rejects_mismatched_block_ids`
  - `edited_block_keeps_id_gap_source_and_baseline`
  - `word_and_grapheme_movement_cross_leaves`, `selected_text_joins_leaves_and_blocks`
- **Done criteria** `cargo test -p rich-text --lib editing::tests` reports 26 passed; `cargo build -p rich-text` succeeds.

### Task 6 Editing session: undo, redo and `edited_source`

- **Purpose** Organize transactions into an undo stack, maintain the serialization result and the "is edited" flag, and make composition change only the display while committing becomes one undo step. The spec's `Changed` and `edited_source` semantics land here.
- **Prerequisites** Task 3's `serialize`; task 5's `plan` and `apply`; task 1's `EditSession` declaration.
- **Files** Modify `library/rich-text/src/session.rs`: implement task 1's signatures, adding `#[cfg(test)] mod tests` at the end.
- **Interfaces** Implement task 1's signatures:
  - `new(document)`: call `ensure_editable_leaf`, set the selection to a caret at `first_position()`, set `history = UndoHistory::new().max_undos(100)` and `serialized = serialize(&document)?`, and set `edited = serialized != document.original`.
  - `edit(operation)`: read-only returns `ReadOnly`; if a composition is in progress, first `commit_composition(None)`; for `ToggleMark` with a collapsed selection, toggle `stored_marks` and return `Selection`; for other operations, `plan` and then go to `commit` (see step 2). When `Delete` planning returns `InvalidEdit` while the caret is at the start of a leaf and the previous block is a table, instead move the caret to the end of the last cell of the table and return `Selection`.
  - `apply_planned(transaction)`: read-only returns `ReadOnly`; first discard the in-progress composition (without committing the pre-edit text); otherwise go to `commit` without input coalescing.
  - `undo` / `redo`: first discard the in-progress composition; take the transaction group returned by `UndoHistory::undo` or `redo` and `apply` it in reverse or forward order; set the selection to the earliest transaction's `selection_before` (undo) or the last transaction's `selection_after` (redo); recompute the serialization; return `Content`. With nothing to undo, return `Unchanged` (when a composition was discarded, return the `Display` of the block containing that composition). Read-only returns `ReadOnly`.
  - `set_selection`: when the selection differs, clear `stored_marks` and `typing_end` and return `Selection`; if a composition is in progress, commit it first.
  - `set_read_only(true)`: cancel the composition; return `Selection` (so the view redraws).
  - `compose(text, selected)`: read-only returns `ReadOnly`; an empty `text` is equivalent to `cancel_composition`. With no composition: when the selection spans leaves, collapse it to its start without deleting text, record the selection for commit, and set `replaced` to an empty range; a selection within one leaf sets `replaced` to the selected range. With an existing composition, replace only `text` and `selected`. Does not modify the document; returns `Display(block)`.
  - `commit_composition(text)`: with no composition returns `Unchanged`; replace the recorded cross-leaf selection with the committed text in one undo step, or for a single-leaf composition plan one `ReplaceRange { range: replaced }` using `text` (or the current composition text when `None`) and commit it (when the result is a no-op, do not write history per the `commit` rules); when the text, `replaced`, and recorded selection are all empty, only clear the composition and return `Display`.
  - `cancel_composition()`: clear the composition and return `Display(block)`; with no composition returns `Unchanged`.
  - `display_leaf(block, leaf)`: for the leaf containing the composition, return a copy with `replaced` replaced by the composition text and an `Underline` mark added over that range; otherwise return a borrow.
  - `edited_source()`: return `Some(&serialized)` when `edited` is true, otherwise `None`.
- **Steps**
  1. Read `onUpdate` in `master:packages/ext/md/src/index.vue` (keeping the original line endings when writing back) and `updateText` in `master:apps/web/src/pages/workspace/panels/document/documentSession.ts` (not marking dirty when the text equals the current text). Keep: only an actual change counts as edited; undoing back to the original text does not count as edited. Discard: saving, revision numbers and Vue state (they belong to `app`).
  2. Implement the private `commit(transaction, coalesce: bool) -> Result<SessionChange, EditError>` in `session.rs`: when the transaction's `removed` and `inserted` are entirely identical in `content` and `gap_before`, treat it as a no-op — do not apply, do not write history, do not recompute serialization and do not change `edited`, and only update the selection when it actually changed and return `Selection`, otherwise return `Unchanged`; otherwise `apply` the forward transaction; when `serialize` fails, `apply` in reverse and return that error (the document and selection are unchanged); after success, when `coalesce` is true, merge into the previous group using `start_grouping`/`push`/`end_grouping`, otherwise `push` directly; update the selection, `serialized` and `edited`; return `Content(vec![Splice { at, removed, inserted }])`.
  3. Implement input coalescing in `session.rs`: when `InsertText`'s text is a single grapheme cluster, the caret equals `typing_end` and the selection is collapsed, set `coalesce = true`; after committing, set `typing_end` to the new caret; other operations, undo, redo, composition commit and `set_selection` elsewhere all clear `typing_end`.
  4. Implement composition and read-only in `session.rs`.
- **Cautions and pitfalls**
  - `UndoHistory` comes from `gpui_kit::base::UndoHistory` and is a pure data structure that needs no `App`; do not set `group_interval`, as coalescing is fully determined by the deterministic rules in step 3.
  - After an undo, a block's `content` returns to the baseline and `is_pristine` becomes true automatically, so "undo back to the original content" makes `edited` false; no extra "was it original" flag is needed.
  - During composition, `edited_source` reflects only committed content; compositions never enter the undo stack.
  - The transaction group returned by `undo` is "newest first", applied in reverse one by one; `redo` is "oldest first".
- **Logging and i18n**
  - Each commit: `tracing::trace!(operation, blocks_removed, blocks_inserted, "rich text edit applied")`, where `operation` is a fixed lowercase category (`insert_text`, `delete`, `split_block`, `toggle_mark`, `replace_range`, `fragment`, `planned`, etc.). Undo and redo: `tracing::trace!(transactions, "rich text undo")` and `"rich text redo"`. Composition: `tracing::trace!(phase, utf8_len, "rich text composition")`, where `phase` is `start`, `update`, `cancel` or `commit`.
  - A serialization failure after commit with rollback: `tracing::warn!(error = %error, "rich text edit rolled back")`, logged once here.
  - No i18n: error variants reuse task 1's keys.
- **Tests** (`mod tests` in `session.rs`)
  - `undo_back_to_original_clears_edited_source`, `retyping_original_text_clears_edited_source`
  - `consecutive_typing_coalesces_into_one_undo_step`, `caret_move_breaks_typing_group`, `redo_is_cleared_by_new_edit`, `history_keeps_one_hundred_steps`
  - `composition_updates_display_only` (`edited_source` is `None` and `display_leaf` contains the composition text)
  - `composition_commit_is_one_undo_step`, `composition_cancel_leaves_document_untouched`, `composition_over_selection_restores_on_cancel`
  - `read_only_rejects_edits_but_allows_selection`
  - `failed_serialization_rolls_back`: use `apply_planned` to commit a transaction inserting a `TableGrid` whose two cells' spans occupy the same slot (an invalid layout); `write_table_html` is a stub returning an error before task 11, and after task 11 it likewise returns an error because `table_map` validation fails. Assert that `UnsupportedStructure` is returned and that the document blocks, the selection and `edited_source` are the same as before the commit.
  - `backspace_into_table_moves_caret`
- **Done criteria** `cargo test -p rich-text --lib session::tests` reports 17 passed; `cargo build -p rich-text` succeeds.

### Task 7 GPUI editing view

- **Purpose** Present the session as a focusable, selectable, keyboard-editable GPUI entity and implement the spec's public contract. Rendering reuses the Kit's `editor_host` and does not draw text layout itself.
- **Prerequisites** Task 6's `EditSession`; task 5's movement and selection functions; the theme task sheet tasks that provide body and selection tokens (`AppTheme`, `ThemeRegistry`, `ThemePreference`).
- **Files**
  - Modify `library/rich-text/src/editor.rs`: replace task 1's stub with the complete implementation (calling only `table_view::render_table` and the stubs of the `table` module, and modifying neither file).
  - Create `library/rich-text/tests/editor.rs`: integration tests.
- **Interfaces** Implement the spec contract (signatures in task 1). The private fields and crate-internal methods of `RichTextEditor`:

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

  `after_change`: for `Content`, rebuild the corresponding `RenderedBlock` for each `Splice` and `list_state.splice(at..at + removed, inserted)`, emit `EditorEvent::Changed`, and call `window.notify_text_input_changed(&focus_handle)`; for `Display(block)`, rebuild only that block; for `Selection`, call `window.notify_text_selection_changed(&focus_handle)`; for anything other than `Unchanged`, call `cx.notify()` and scroll the caret's block into view (`list_state.scroll_to_reveal_item`). Tasks 8, 10 and 11 submit changes through it.

  `execute` maps public commands to `EditOperation` or session actions: `ToggleMark`, `SetBlockType`, `ToggleQuote`, `ToggleList`, `SetAlignment`, `ToggleTask`, `Undo`, `Redo`, `InsertText`, `InsertMarkdown`, `InsertImage`, `InsertTable`, `Table`. `ToggleTask` checks the task list item at the caret; `InsertMarkdown` parses with `parse_fragment` and inserts as `InsertFragment`; `InsertImage` inserts `U+FFFC` and an `Atom`; `InsertTable` generates a GFM table of `rows × columns` where `rows` includes the header row; `Table` calls `table::plan_table_operation`. `find` recomputes matches with `search::find` and selects the next (direction decided by `forward`), `replace_current` replaces the current match, and `replace_all` commits one transaction planned by `search::plan_replace`. `has_opaque_blocks` delegates to `document.has_legacy_table()` or any `BlockContent::Opaque`. `provide_image` stores into `images` and calls `cx.notify()`.
- **Steps**
  1. Read `editorOptions` (`aria` attributes, `handleClick`), `handleShortcut` and `setMode` in `master:packages/ext/md/src/index.vue`, `rebuild`, `locked` and `copyText` in `master:packages/nodes/textNode/src/markdownEditor.vue`, and `master:packages/nodes/textNode/src/markdownPreview.vue`. Keep: selecting and copying while read-only, switching modes without changing the original text, and the multiline text box role. Discard: Vue components, the mode toolbar and hint text (they belong to `ui`), and `master`'s default source rule of 50,000 characters or 1,000 lines (the `ui` decides when to call `open`).
  2. Implement `open` in `editor.rs`: `parse_document(source)?`; return `UnsupportedStructure` when `has_legacy_table()` is true; `EditSession::new`; create the entity with `cx.new`: `focus_handle = cx.focus_handle()`, `ListState::new(block count, ListAlignment::Top, px(800.))`, build `rendered`, and subscribe with `cx.observe_global::<AppTheme>(|this, cx| { rebuild all rendered; cx.notify() })`.
  3. Implement block to Kit node mapping in `editor.rs` (`gpui_kit::base::text::editor_host`): leaves take text through `session.display_leaf`, construct `Paragraph::default()` and `push(InlineNode::new(text).marks(marks))`; for an image position, first `let mut image = ImageNode::default();`, then assign `image.url`, `image.alt = Some(..)` and `image.title = Some(..)` separately (`ImageNode` has private fields and cannot be built with a struct literal), then `push(InlineNode::image(image))`, and finally `.with_leaf_key(leaf_key(id, leaf number))`; `TextMark` is a struct with bool fields: start from `TextMark::default()` and call `bold()`, `italic()`, `strikethrough()`, `underline()`, `code()`, `highlight(colors.accent.subtle)` and `link(..)` for `Bold`, `Italic`, `Strike`, `Underline`, `Code`, `Highlight` and `Link` in order; `Superscript` and `Subscript` add no visual mark (see open questions). Headings use `BlockNode::Heading`, code blocks use `CodeBlock::from_code(..).with_leaf_key(..)`, quotes and lists use the corresponding `BlockNode` variants, a table where `needs_html` is false uses `Table::new(rows, aligns)`, a table where it is true produces `RenderedBlock::Table`, and an opaque block wraps the result of `editor_host::parse_markdown(raw, Arc::default())` in `BlockNode::Root` (without a leaf key, hence read-only); it returns `Result<Vec<BlockNode>, SharedString>`, and on `Err` the `raw` is shown as one plain-text `Paragraph` and `tracing::debug!(reason = "opaque_render_failed", ...)` is logged, without `unwrap`. `FlowPosition::at` is computed during rebuild and stored in `RenderedBlock::Kit`.
  4. Build the per-frame `RenderContext` in `editor.rs`: take the theme from `cx.try_global::<AppTheme>()`; when absent, use `ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)`. After `TextViewStyle::from_theme(&gpui_kit::base::Theme::global(cx))`, call `with_foreground(colors.text.primary)`, `with_muted_foreground(colors.text.muted)`, `with_link(colors.accent.text)`, `with_selection(colors.state.selected)`, `with_code_background(colors.surface.sunken)`, `with_border(colors.border.default)` and `with_dark(match theme.mode { ResolvedMode::Light => false, ResolvedMode::Dark => true })` in order; `RenderContext::new(style).with_body_font_size(theme.style.font.size_md)`; you must set both `with_image_source` (returning `ImageSource::Custom(Arc::new(|_, _| None))` for every address, that is, a placeholder that loads nothing) and `on_link_click` (a no-op in this task, completed in task 10), otherwise the Kit would load remote images itself or call `App::open_url`.
  5. Implement `Render` in `editor.rs`: the outer `div().id("rich-text-editor").key_context("RichTextEditor").track_focus(&self.focus_handle).role(Role::MultilineTextInput).aria_label("Rich text editor").size_full()`, attaching `on_key_down`, `on_mouse_down`, `on_mouse_move` and `on_mouse_up`, with `.test_support()` at the end of the chain to register test observation; the child is `EditorElement` (see the code sketch), whose content is `list(list_state, render closure).size_full()` (the list must fill the editor, otherwise the first frame has zero height and no text is drawn). The render closure captures `Rc<Vec<RenderedBlock>>`, `RenderContext` and a clone of `AppTheme`: `Kit` calls `node.render_with_id(("rich-text-block", id.0), flow, &render_context, window, cx)`, and `Table` calls `table_view::render_table`.
  6. Implement `EditorElement` in `editor.rs`: in `prepaint`, compute decorations with `editing::selection_ranges` and `table::cell_selection` (color `colors.state.selected`), and in `collect_leaf_geometry(decorations, || content.prepaint(window, cx))` prepaint the content and write the geometry back to the entity; in `paint`, draw the content first, then, when focused, not read-only and the leaf at the selection head has geometry, draw a caret of width `px(2.)`, height `caret_height()` and color `colors.text.primary`, and finally call `window.handle_input(&focus_handle, ElementInputHandler::new(bounds, editor.clone()), cx)`.
  7. Implement mouse behavior in `editor.rs`: on press, focus and find the leaf geometry containing the point (when none, take the vertically nearest), and get the offset with `caret_for_position`; a single click sets the caret, Shift-click extends, a double click uses `word_selection`, a triple click selects the whole leaf; holding and moving extends the selection head; release ends the drag.
  8. Implement `on_key_down` in `editor.rs`. `Mod` is Cmd on macOS and Ctrl on other platforms (tested with `Modifiers::secondary(cx)`). During composition (`session.composition().is_some()`) handle no key and do not stop propagation. Call `cx.stop_propagation()` only when a key in the table below matches; other keys (including printable characters) are not handled and do not stop propagation, and go to the input handler. Shortcuts follow the default key bindings of the Tiptap extensions used by `master`:

     | Key | Action |
     |---|---|
     | ←/→, Shift extends | Grapheme movement; Alt on macOS and Ctrl on other platforms moves by word; Cmd on macOS moves to line start and end (computed with geometry) |
     | ↑/↓, Shift extends | Take a position in the geometry of the previous or next line at the current caret x coordinate; without geometry, fall back to the start or end of the adjacent leaf |
     | Home/End; Cmd+↑/↓ on macOS, Ctrl+Home/End elsewhere | Line start and end; document start and end |
     | Backspace/Delete; Alt (macOS) or Ctrl plus delete | `Delete(direction, Grapheme)`; by word |
     | Enter; Shift+Enter or Mod+Enter | `SplitBlock`; `InsertHardBreak` |
     | Tab/Shift+Tab | `table::tab_target`; when `None`, not handled (focus can leave) |
     | Mod+A, Mod+C, Mod+X | Select all; copy `selected_text` to the clipboard (also when read-only); cut (copy only when read-only) |
     | Mod+Z; Mod+Shift+Z or Mod+Y | Undo; redo |
     | Mod+B, Mod+I, Mod+U, Mod+Shift+S, Mod+E, Mod+Shift+H, Mod+., Mod+, | Bold, italic, underline, strikethrough, inline code, highlight, superscript, subscript |
     | Mod+Alt+0, Mod+Alt+1–6, Mod+Alt+C | Body, headings 1–6, code block |
     | Mod+Shift+7, Mod+Shift+8, Mod+Shift+9, Mod+Shift+B | Ordered, unordered, task list; quote |
     | Mod+Shift+L, E, R, J | Left, center, right, justify alignment |

     Modifying keys return directly when read-only (no error, no event). When `edit` returns an error, keep the buffer and selection, log, and emit no event.
  9. Implement `edited_source` (delegating to the session) and `set_read_only` (delegating to the session and then `after_change`) in `editor.rs`.
  10. Write `tests/editor.rs`.
- **Code sketch**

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

  How integration tests mount it (each test file writes its own copy and does not extract a shared module):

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
- **Cautions and pitfalls**
  - GPUI automatically provides `IntoElement` for every type that implements `Element`; do not hand-write `impl IntoElement` for `EditorElement`, as it would conflict with the blanket implementation (E0119).
  - `Element::prepaint` returns `Self::PrepaintState`, and the `request_layout` state type must also be the laid-out child element; `AnyElement` does not implement `Clone`, so `EditorElement` takes the content with `Option::take`, returns it from `request_layout`, and keeps using the same one in `prepaint`/`paint`.
  - `window.find` comes from `gpui_kit::test::TestWindowExt` and only observes elements with `.test_support()` at the end of their chain; without `.test_support()` the registered path is `<none>`.
  - Updating the entity (writing geometry back) inside `EditorElement::prepaint` is safe because the editor entity is not inside an `update`; do not call `update` on itself inside `Render::render`.
  - `collect_leaf_geometry` returns only leaves prepainted in the current frame; leaves outside the virtual list have no geometry, so the caret, vertical movement and input method bounds must all handle the "no geometry" case.
  - Leaf decoration ranges are counted in leaf text bytes, and an image counts as one `U+FFFC` (consistent with this package's leaf text).
  - Printable characters and input method text arrive through `EntityInputHandler` (task 8); if `on_key_down` calls `stop_propagation` for them, input is lost.
  - If the global shortcuts of `ui` conflict with the table above, `ui` wins; the editor handles only the keys that reach it.
  - Do not write `use gpui_kit::*` in test files (it shadows `#[test]`); import types explicitly. The expansion of `#[gpui_kit::test]` needs `extern crate gpui_kit as gpui;`.
  - The headless test window has text layout; if a platform's test text system produces no geometry, click tests should compute coordinates from the bounds of `window.find(("rich-text-block", block number))` rather than relax assertions.
- **Logging and i18n**
  - Successful `open`: `tracing::debug!(blocks, bytes, duration_ms, "rich text editor opened")`; refusal: `tracing::debug!(reason = "legacy_table", "rich text open refused")` (the error is handled and logged by the host, not logged as `warn` here).
  - Edit failure: `tracing::debug!(error = %error, "rich text edit failed")`, logged once at the keyboard handler.
  - No i18n: the control shows no text; the root element's accessible label is the English `Rich text editor`. The `open` error is shown by `ui` per task 1's keys.
- **Tests** (`tests/editor.rs`, `#[gpui_kit::test]`)
  - `opening_without_edits_reports_no_edited_source`: for the four fixtures (`readme-mixed-html.md` and `complex-html-table.md` both contain HTML tables and are expected to return `UnsupportedStructure` before task 11), branch on the `open` result: assert `edited_source() == None` on `Ok`, and assert `UnsupportedStructure` on `Err`.
  - `open_refuses_unparseable_html_table`: `"<table><tr><td><table><tr><td>x</td></tr></table></td></tr></table>\n"` returns `UnsupportedStructure` (still true after task 11).
  - `backspace_emits_changed_and_updates_edited_source`: subscribe to events, click at the end of a paragraph and press Backspace; receive one `Changed` and `edited_source` is the full text without the last character.
  - `undo_to_original_emits_changed_and_clears_edited_source`
  - `shift_arrow_extends_selection_across_blocks`: Shift+→ twice from the end of the first paragraph, then Mod+C, and the clipboard holds across-block text.
  - `read_only_keeps_selection_and_copy`, `typing_keys_are_ignored_in_read_only_mode`
  - `mod_b_toggles_bold_on_selection`
  - `find_and_replace_all_update_edited_source`: `find` returns the match count and selects the first, and `replace_all` updates `edited_source`.
  - `render_without_app_theme_uses_builtin_fallback`: opening and rendering a frame without setting `AppTheme` does not crash.
  - `editor_root_exposes_multiline_text_role`: `window.find("rich-text-editor").role() == Some(Role::MultilineTextInput)`.
- **Done criteria** `cargo test -p rich-text --test integration editor::` reports 12 passed; `cargo build -p rich-text` succeeds with only `dead_code` warnings remaining.

### Task 8 Input methods

- **Purpose** Connect to the platform input method through GPUI's `EntityInputHandler`: composition changes only the display, committing becomes one undo step, and the candidate window is positioned at the composition text. Without it, the control receives no text input at all.
- **Prerequisites** Task 7's `RichTextEditor` internal methods `session`, `session_mut`, `leaf_geometry` and `after_change`; task 6's composition interface.
- **Files**
  - Modify `library/rich-text/src/input.rs`: replace the empty implementation.
  - Create `library/rich-text/tests/ime.rs`.
- **Interfaces** `impl EntityInputHandler for RichTextEditor`. The "document" an input method sees is the display text of the leaf at the selection head (`display_leaf`, including the composition), and all ranges are UTF-16 indexes into that text:

  | Method | Behavior |
  |---|---|
  | `text_for_range` | Convert the UTF-16 range to UTF-8 (shrinking to character boundaries), return the substring, and write the actual range back to `adjusted_range` |
  | `selected_text_range` | During composition, return the selection within the composition (`selected` is `None` means the end of the composition); otherwise, when both ends of the selection are in the same leaf, return that range and `reversed`, and when they span leaves, return an empty range at the selection head |
  | `marked_text_range` | The composition range (from `replaced.start`, of the composition text length); `None` when there is no composition |
  | `unmark_text` | `commit_composition(None)` |
  | `replace_text_in_range(range, text)` | During composition: `commit_composition(Some(text))` when `range` is `None` or equals the composition range; otherwise cancel the composition first and then handle it as an ordinary replacement. Not composing: `SplitBlock` when `text` is `"\n"`; `ReplaceRange` when `range` is `Some`; `InsertText` when it is `None` |
  | `replace_and_mark_text_in_range(range, text, selected)` | At the start of composition, when `range` is `Some`, first set the selection to that range; then `compose(text, selected converted to UTF-8)`; an empty `text` means cancel |
  | `bounds_for_range(range, element_bounds)` | Find the start with the leaf geometry `position_for_index`, take the width up to the end of the range (when on the same line) or `px(1.)`, and the height from `line_height()`; return `None` without geometry |
  | `character_index_for_point(point)` | Convert to UTF-16 after the geometry `index_for_position` |
  | `accepts_text_input` | `!session.read_only()` |
  | `text_length_utf16` | The UTF-16 length of the current leaf's display text |

  Every modifying method hands the session's returned `SessionChange` to `after_change`. Errors (including `ReadOnly`) emit no events and are logged per the logging rules.
- **Steps**
  1. Read the Kit's reference implementation and tests: `replace_and_mark_text_in_range` and its tests in `gpui-base-0.12.0/src/input/base/state.rs`, `gpui-kit-0.12.0/tests/integration/input/composition.rs`, and `TestInput` in `gpui-kit-0.12.0/src/test/input.rs` (source locations: directories of the same name under `~/.cargo/registry/src/*/`). Keep: an empty pre-edit cancels, `unmark` keeps the text, UTF-16 range semantics, and one undo step for a whole composition.
  2. Write the UTF-16 and UTF-8 conversion functions in `input.rs` (clamping out-of-bounds values to the text length, and aligning forward to character boundaries when landing inside a surrogate pair or a multi-byte character).
  3. Implement each method in the table in `input.rs`.
  4. Write `tests/ime.rs`, driving `compose_text`, `commit_text` and `unmark_text` with `gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, editor.clone()), window)`, and typing ordinary text with `window.input`.
- **Cautions and pitfalls**
  - The document does not change during composition: do not call `edit` in `replace_and_mark_text_in_range`.
  - `ElementInputHandler` is installed once per frame in `paint` (task 7) and only takes effect for the focused entity; tests click the edit area to focus first.
  - The test bridge drives only the protocol, not real input methods, candidate windows or platform event conversion; real-platform acceptance is in task 12.
  - Do not call `update` on the editor entity from an `EntityInputHandler` method (methods already run inside an entity update); modify `self` directly.
- **Logging and i18n** The `trace` for each composition phase is logged by task 6; this task only logs `tracing::trace!(reason, "rich text input range adjusted")` when a conversion fails. No i18n: input methods produce no text.
- **Tests** (`tests/ime.rs`)
  - `composition_start_and_update_do_not_mark_edited`: after `compose_text(None, "n", Some(1..1))` and `compose_text(None, "ni", Some(2..2))`, `edited_source() == None`, no `Changed` was received, and `marked_text_range` is correct.
  - `composition_cancel_restores_original`: after `compose_text(None, "", None)` there is no `Changed` and `edited_source() == None`.
  - `composition_commit_forms_one_undo_step`: after `n`→`ni`→committing "你" one `Changed` is received; one Mod+Z returns to the original text and `edited_source() == None`.
  - `composition_ranges_use_utf16`: when the leaf contains `🦀`, replacement and mark ranges are counted in UTF-16.
  - `composition_replacing_selected_text_restores_on_cancel`
  - `unmark_keeps_preedit_text`
  - `bounds_for_marked_range_returns_window_rect`: returns `Some` and lies within the edit area bounds.
  - `text_input_is_refused_in_read_only_mode`: `accepts_text_input` is false and `window.input("a")` does not change the content.
  - `newline_commit_splits_block`
  - `plain_typing_inserts_text_and_coalesces_undo`: after `window.input("abc")` one Mod+Z reverts three characters.
- **Done criteria** `cargo test -p rich-text --test integration ime::` reports 12 passed; `cargo build -p rich-text` succeeds.

### Task 9 Find and replace engine

- **Purpose** Provide find and replace computation that does not depend on GPUI, with a replacement forming one undo step. The host uses it through `RichTextEditor::find`, `replace_current` and `replace_all`.
- **Prerequisites** Task 5's `Transaction` and `plan`; task 6's `EditSession::apply_planned` (the tests `replace_all_is_one_transaction` and `replace_in_read_only_session_fails` call it); task 2's data types; task 7 having written the public find methods of `editor.rs`.
- **Files** Modify `library/rich-text/src/search.rs`: implement task 1's signatures, adding `#[cfg(test)] mod tests` at the end.
- **Interfaces** Implement task 1's signatures:
  - `find(document, query)`: search within each leaf's text (never across leaves or in opaque blocks); when `case_sensitive` is false, compare by the Unicode lowercase sequence of characters and return ranges as original byte ranges; an empty query returns nothing; matches do not overlap and go left to right.
  - `plan_replace(document, selection, query, matches, replacement)`: first recompute with `find` and confirm every entry in `matches` still exists, otherwise return `InvalidEdit`; merge into one transaction by block (one `with_content` per affected block), with replacement text inheriting the marks at the start of the match; `selection_after` is the end of the last replacement.
- **Steps**
  1. Read `openSearch`, `searchStatus` and the find panel template in `master:packages/ext/md/src/index.vue`. Keep: case-insensitive by default, previous/next, replace all. Discard: the storage form and panel of the Tiptap `FindAndReplace` extension (they belong to `ui`).
  2. Implement matching in `search.rs`: build a `(original byte offset, lowercase character)` sequence for the leaf text, lowercase the query the same way, do a substring match on the character sequence and map back to byte ranges.
  3. Implement replacement planning in `search.rs`.
  4. Do not write `dead_code` suppressions; the public methods are already wired in task 7.
- **Cautions and pitfalls**
  - Lowercasing can change byte length (such as `İ`), so you cannot lowercase the whole text first and then slice by byte index.
  - `U+FFFC` does not take part in matching unless the query itself contains it (a `U+FFFC` in the query is removed first).
  - Read-only sessions are rejected by `EditSession::apply_planned`; this module does not check read-only.
- **Logging and i18n** At the end of `find`, log `tracing::trace!(matches, duration_ms, "rich text search")`; never log the query text. No i18n: find panel text belongs to `ui`.
- **Tests** (`mod tests` in `search.rs`)
  - `find_is_case_insensitive_by_default`, `find_respects_case_sensitive_flag`
  - `find_maps_offsets_through_case_folding`
  - `find_skips_opaque_blocks_and_image_atoms`
  - `replace_all_is_one_transaction`: after committing through `EditSession::apply_planned`, one undo restores everything.
  - `replace_rejects_stale_matches`
  - `replace_in_read_only_session_fails`: `apply_planned` returns `ReadOnly`.
- **Done criteria** `cargo test -p rich-text --lib search::tests` reports 7 passed; `cargo build -p rich-text 2>&1 | grep 'src/search.rs'` produces no output.

### Task 10 Links, images, task lists and paste

- **Purpose** Hand link activation and image requests to the host for authorization, make task lists clickable, and support pasting Markdown text. These are all acceptance items of the spec's "behavior and data".
- **Prerequisites** Task 7's view (`editor.rs`); task 5's `ToggleTask` and `InsertFragment`; task 2's `parse_fragment`.
- **Files**
  - Modify `library/rich-text/src/editor.rs`: add this task's behavior on top of task 7's implementation.
  - Create `library/rich-text/tests/interaction.rs`.
- **Interfaces** No new public items. `editor.rs` adds:
  - The `RenderedBlock::TaskList { id: BlockId, list: List }` variant: task lists (any item with `checked` as `Some`) are drawn by this module.
  - The private fields `images: HashMap<String, Arc<Image>>` and `requested_images: HashSet<String>`.
  - The root element attaches `on_drop::<ExternalPaths>`: place the caret at the drop point and emit `EditorEvent::PasteRequested { text: None, paths }`; the paste key emits `PasteRequested { text, paths }` and does not insert directly inside the control; the host decides how to handle it and calls `execute(InsertMarkdown)` (or `InsertText` inside code blocks) or `provide_image` + `execute(InsertImage)`.
- **Steps**
  1. Read `editorProps.handleClick`, `handlePaste`, `pasteImages` and `queueImages` in `master:packages/ext/md/src/index.vue`, `loadMarkdownImage` and `resolveMarkdownPath` in `master:packages/ext/md/src/markdownContent.ts`, and `openLink` in `master:packages/nodes/textNode/src/markdownPreview.vue`. Keep: in edit mode a link opens only with Ctrl/Cmd click and in preview (read-only) mode a single click opens it; `text/markdown` or plain text is parsed as Markdown before insertion; plain text pasted inside a code block; images are not loaded by default and are authorized by the host. Discard: resolving relative paths and reading files inside the control (the host does this with `text::resolve_relative_path` and `app`), and writing images to disk (`queueImages` writing files belongs to the host).
  2. Complete `on_link_click` in `editor.rs`: when read-only or the `secondary` modifier is held, emit `EditorEvent::LinkActivated(href.to_string())` through the captured `WeakEntity<RichTextEditor>` (`href` is the raw address from the original text); otherwise do nothing and let mouse handling place the caret. Log the error of `WeakEntity::update` with `if let Err(error)` at `trace`, without discarding it.
  3. Collect image `src` values during block rebuild in `editor.rs`; in `render`, if an address that has not been requested appears, add it to `requested_images` and emit one `EditorEvent::ImageRequested(source)` with `cx.defer_in(window, ...)` (each new image in the same frame emits once). `with_image_source` first looks in `images` and returns `ImageSource::Image` on a hit, otherwise returns the placeholder.
  4. Draw task lists in-house in `editor.rs`: one row per item, with a checkbox on the left `div().id(("rich-text-task", (block number << 20) | item number)).role(Role::CheckBox).aria_toggled(Toggled::True/False)` (border `colors.border.default`, filling `colors.accent.default` when checked); clicking calls `edit(ToggleTask { block, leaf: the item's first leaf })` and `after_change`; clicking does not toggle when read-only; on the right is the Kit rendering of the item's child blocks (with leaf keys).
  5. Add Mod+V to the key table in `editor.rs`: ignore when read-only; read `cx.read_from_clipboard()`, collect the text and file paths into `PasteRequested { text, paths }` and emit it, without modifying the document directly. The root element also attaches `on_drop::<ExternalPaths>`, converting the drop point to a caret position and then emitting `PasteRequested { text: None, paths }`. `on_drop` carries no coordinates; the drop point is recorded by a simultaneously registered `on_drag_move::<ExternalPaths>`. The host parses text into blocks as Markdown; the control has no public command for inserting blocks, and the opaque block hint (`parse_fragment`) of this task is not wired yet.
  6. Write `tests/interaction.rs`.
- **Cautions and pitfalls**
  - The closures of `on_link_click` and `with_image_source` require `Send + Sync`; `WeakEntity` satisfies this and `Rc` does not, so do not capture `Rc`.
  - Calling `cx.emit` directly in `render` would deliver events to the host during rendering; use `defer_in` to postpone until after rendering.
  - The host subscribes to events only after `open` returns, so do not emit `ImageRequested` inside `open`.
  - Opaque blocks in a paste (such as HTML) are inserted as new opaque blocks and stay read-only; do not try to parse them into anything other than editable content.
- **Logging and i18n**
  - Links: `tracing::debug!(kind, "rich text link activated")`, where `kind` is `"external"` (`http`, `https`, `mailto`), `"anchor"` (starting with `#`) or `"relative"`; do not log the address.
  - Images: `tracing::debug!(count, "rich text images requested")`.
  - Paste/drop: `tracing::debug!(kind, bytes, paths, "rich text paste")`, where `kind` is `"text"`, `"files"` or `"mixed"`; do not log text or paths.
  - No i18n: the checkbox accessible label is the English `Task`; there is no other text.
- **Tests** (`tests/interaction.rs`; the host subscribes to `PasteRequested` inside the test and either calls `execute(InsertMarkdown)` (`InsertText` inside code blocks) or `provide_image` + `execute(InsertImage)` per event)
  - `secondary_click_on_link_emits_link_activated`: for the document `"见 [说明](../docs/a.md)\n"`, Mod-clicking the link receives `LinkActivated("../docs/a.md")`.
  - `plain_click_on_link_places_caret`: without a modifier, clicking emits no event, and typing afterwards inserts near the link.
  - `read_only_click_on_link_emits_link_activated`
  - `images_render_as_placeholder_and_emit_image_requested_once`: for an inline document containing only an image paragraph, one `ImageRequested(src)` is received after the first frame and no repeat on further rendering; after calling `provide_image` the image source resolves.
  - `task_checkbox_click_toggles_and_undoes`: after clicking the first checkbox of `- [ ] 任务`, `edited_source` contains `- [x]`, and after Mod+Z it is `None`. The task list in the large fixture is outside the first screen of the virtual list, so the click test uses a minimal document.
  - `paste_emits_paste_requested_and_host_inserts_blocks`, `paste_in_code_block_host_inserts_plain_text`, `paste_with_image_only_reports_paths`, `paste_is_ignored_in_read_only_mode`, `file_drop_emits_paste_requested_with_paths`
- **Done criteria** `cargo test -p rich-text --test integration interaction::` reports 10 passed; `cargo test -p rich-text --test integration editor::` still all passes; `cargo build -p rich-text` succeeds.

### Task 11 Complex tables

- **Purpose** Read and write legacy HTML tables with row spans, column spans, multi-paragraph cells and headers not in the first row, and support cell selection, keyboard navigation, row and column insertion and deletion, merging and splitting, and undo. Until it is done, opening a document containing such tables returns `UnsupportedStructure` and the host falls back to the source editor (the conclusion in the spec's open question).
- **Prerequisites** Task 4's `parse_fragment_nodes`, `leaf_from_element`, `write_leaf_html` and `escape_attribute`; task 6's session; task 7's view and the `table_view::render_table` call site.
- **Files**
  - Modify `library/rich-text/src/table.rs`: implement task 1's signatures, adding `#[cfg(test)] mod tests` at the end.
  - Modify `library/rich-text/src/table_view.rs`: implement `render_table`.
  - Create `library/rich-text/tests/table.rs`.
- **Interfaces** Implement task 1's signatures:
  - `table_map(grid)`: place cells into `width × height` slots per HTML table layout rules (row by row, skipping slots occupied by row spans from above); `slots[row * width + column]` is the `(row number, index of the cell within the row)` occupying that slot. Overlapping slots, inconsistent row widths or empty slots return `InvalidEdit`.
  - `parse_table_html(raw)`: the fragment must be exactly one `table`, and the subtree may contain only `colgroup`, `col` (`style`), `thead`, `tbody`, `tr`, `th` and `td`; cells allow only `colspan`, `rowspan`, `colwidth` (comma-separated integers) and `style` (containing only `text-align`), and content may be only several `p` elements (converted via `leaf_from_element`) or direct inline content (treated as one paragraph); the `style` of `table` is ignored. Nested tables, other tags or attributes and `table_map` failure all return `UnsupportedStructure`. `column_aligns` takes the alignment of each column's cell in the first row.
  - `write_table_html(grid)`: call `table_map` first, returning `UnsupportedStructure` on failure; otherwise write a single line `<table style="min-width: {25 × column count}px"><colgroup>{per column <col style="min-width: 25px">, or <col style="width: {width}px"> when the column has a width}</colgroup><tbody>{rows}</tbody></table>`; cells are `<th|td colspan="c" rowspan="r"[ colwidth="w1,w2"][ style="text-align: x"]>`, with content `<p>` + `write_leaf_html` + `</p>` per paragraph.
  - `cell_selection(document, selection)`: when both ends of the selection are in different cells of the same table, return the leaf numbers of all cells in the smallest rectangle covering the two end cells (expanded to include every partially covered row-span or column-span cell); otherwise `None`.
  - `tab_target(document, selection, forward)`: when the caret is inside a table cell, return `Move` to the first leaf of the next (or previous) cell; pressing Tab in the last cell returns `Plan` (a transaction inserting a row after, with the caret moved to the first cell of the new row); outside a table returns `None`.
  - `plan_table_operation(document, selection, operation)`:

    | Operation | Semantics (consistent with prosemirror-tables) |
    |---|---|
    | `InsertRowBefore`/`After` | Insert a row before or after the row of the caret's slot; row-spanning cells crossing the insertion boundary get `row_span + 1` and no cell is created in the new row for that column; the `header` of new cells follows the cell in the same column of the adjacent row |
    | `DeleteRow` | Delete the rows covered by the selection; row-spanning cells starting in that row move down to the next row with `row_span - 1`, and those crossing in from above get `row_span - 1`; deleting all rows is equivalent to `DeleteTable` |
    | `InsertColumnBefore`/`After`, `DeleteColumn` | The same in the column direction, adjusting `col_span`, `col_widths` and `column_aligns` |
    | `MergeCells` | Requires a `cell_selection` rectangle that does not partially cover any spanning cell, otherwise `InvalidEdit`; merge into the top-left cell with spans covering the rectangle, and paragraphs concatenated row by row (skipping empty paragraphs, keeping at least one) |
    | `SplitCell` | When the caret's cell has a span greater than 1, split it into 1×1 cells: the original content stays in the top-left cell, the others get one empty paragraph each, and `header` is carried over; otherwise `InvalidEdit` |
    | `DeleteTable` | Replace the table block with one empty paragraph block |

    The result is validated through `table_map` and forms one transaction.
- **Steps**
  1. Read `tableTools`, `editTable` and `insertContent("table")` in `master:packages/ext/md/src/index.vue`, and `needsHtml` in `master:packages/ext/md/src/markdownExtensions.ts`. Keep: row and column insertion and deletion, deleting a table, and deciding GFM or HTML by `needsHtml` after table edits. Add (required by the spec and not offered by the `master` toolbar): merging and splitting cells.
  2. Implement the placeholder map, parsing and write-out in `table.rs`. After parsing succeeds, task 2's `parse_document` reads legacy tables as `Table`, `has_legacy_table` is no longer true for modelable tables, and `open` no longer refuses.
  3. Implement cell selection, Tab and the operations in `table.rs`; `TableOperation` is called by the host through `EditorCommand::Table` and needs no `dead_code` suppression.
  4. Implement `render_table` in `table_view.rs`: `div().id(("rich-text-table", block number)).role(Role::Table).aria_row_count(height).aria_column_count(width).grid().grid_cols(width)`, outputting each cell row by row: `div().id(("rich-text-cell", block number, row, cell number)).role(header ? (row number == 0 ? Role::ColumnHeader : Role::RowHeader) : Role::Cell).aria_row_index(row).aria_column_index(column).col_span(c).row_span(r)`, with border `colors.border.default`, header background `colors.surface.sunken`, and content being the Kit `Paragraph` rendering (with leaf keys) of each paragraph leaf; when `selected_leaves` contains a leaf of the cell, overlay `colors.state.selected` on the whole cell.
  5. Write the `table.rs` unit tests and `tests/table.rs`.
- **Cautions and pitfalls**
  - CSS grid auto-placement follows the same slot rules as HTML tables (skipping slots occupied by row spans), so cells can be output in source order; do not compute `col_start` by hand.
  - Grid layout has no "row" element, so screen readers may not announce rows; if manual acceptance in task 12 finds that row and column positions are not announced, register the gap per the `issues/` rules.
  - Deleting rows with row-spanning cells is where mistakes are most likely: locate with `table_map` first, then change spans, and finally validate with `table_map` again.
  - Table write-back goes through `markdown_writer::write_block`: when `needs_html` is false it still writes compact GFM (for example after inserting a row into an ordinary GFM table), and when true it writes HTML.
- **Logging and i18n** Table operations: `tracing::trace!(operation, rows, columns, "rich text table edit")`; parse refusal: `tracing::debug!(reason, "rich text table refused")`, where `reason` is `"nested_table"`, `"unknown_markup"` or `"invalid_layout"`. No i18n: table menu text belongs to `ui`; cell accessibility information uses roles and row and column numbers and needs no text.
- **Tests**
  - `table.rs` unit tests: `legacy_table_parses_spans_headers_and_paragraphs` (the fixture table: 3 columns and 4 rows, `(1,0)` spans two rows, `(0,1)` spans two columns, `(1,1)` has two paragraphs, and the first cell of row 4 is a header), `table_map_rejects_overlaps`, `nested_or_unknown_table_markup_is_rejected`, `insert_and_delete_rows_and_columns_respect_spans`, `merge_and_split_cells`, `merge_rejects_partial_span_cover`, `gfm_table_stays_compact_until_merge`, `written_table_reparses_to_same_grid`.
  - `tests/table.rs`: `opens_legacy_table_in_rich_mode`, `unedited_legacy_table_round_trips_bytes` (`edited_source() == None` after opening), `editing_cell_rewrites_only_table_block` (after changing one cell, the headings, paragraphs and image line are identical to the original), `written_table_reopens_with_same_structure` (open `edited_source` again and compare the grid), `tab_moves_between_cells_and_adds_row_at_end`, `cell_selection_is_rectangular_across_spans` (drag-select and copy, and the clipboard contains the text of each cell in the rectangle), `table_edits_undo_and_redo`.
- **Done criteria** `cargo test -p rich-text --lib table::tests` reports 8 passed and `cargo test -p rich-text --test integration table::` reports 8 passed; in `cargo test -p rich-text --test integration editor::`, `opening_without_edits_reports_no_edited_source` takes the `Ok` branch for `complex-html-table.md`; `cargo build -p rich-text 2>&1 | grep -E 'src/table(_view)?\.rs'` produces no output.

### Task 12 Examples, manual acceptance and final acceptance

- **Purpose** Provide real windows for manual acceptance of Chinese pinyin input, candidate windows, high DPI, performance and screen readers, and summarize the automated results. These items cannot be proven by headless tests.
- **Prerequisites** Tasks 8, 9, 10 and 11.
- **Files**
  - Create `library/rich-text/examples/editor.rs`: opens the Markdown file given as a command-line argument (`std::fs::read_to_string`, read-only, never written back); when the argument is absent or reading fails, use `include_str!("../tests/fixtures/complex-html-table.md")`. The window title shows `edited` or `unchanged`, the read-only state and the name of the most recent event; F5 toggles read-only. When `open` fails, the title shows `unsupported structure`.
  - Create `library/rich-text/examples/large_document.rs`: generate a document of at least 100,000 characters (repeated mixed Chinese and English paragraphs, lists and code blocks), a 1,000-row GFM table and a 200-row legacy HTML table with row and column spans; the window title shows the measurements.
- **Interfaces** No additions. Examples use only the public contract and the public `theme` interface.
- **Steps**
  1. `main` of both examples: `gpui_kit::application().run(|cx| { gpui_kit::init(cx); theme::install(ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None), cx); open the window })`; log the error of `gpui_kit::open_window` with `if let Err(error)` and `tracing::error!`, then `cx.quit()`, without `unwrap`.
  2. Measurements in `large_document.rs`: `open_ms` (the time of `RichTextEditor::open`); `first_frame_ms` (from startup to the first `window.on_next_frame` callback); frame intervals: record the time in every `on_next_frame` callback and re-register, counting only intervals under 100 ms and showing the p95 of the last 2 seconds in the title; input latency: an outer `capture_key_down` records the key time, the next frame callback computes the difference, and the title shows the p95 of the last 20 occurrences. The title updates every 500 ms. Do not use `println!`.
  3. Perform manual acceptance per the steps below and write the results into the "manual acceptance" table of this module's delivery PR description (columns: platform and version, input method, display scaling, steps, result, values).
- **Manual acceptance steps**

  | ID | Platform | Steps | Record |
  |---|---|---|---|
  | M1 | macOS (system Simplified Pinyin) | `cargo run -p rich-text --example editor`, type `zhongwen` in a paragraph, and confirm the candidate window sits tightly below the composition text; choose the first candidate; Mod+Z once reverts the whole word; type again and press Esc to cancel, and the title stays `unchanged` | Vertical offset (px) between the candidate window and the composition text, undo count, state after cancellation |
  | M2 | Windows 11 (Microsoft Pinyin) | Same as M1 | Same as M1 |
  | M3 | Linux X11 (IBus `libpinyin`; Fcitx5 `pinyin`, once each) | Same as M1; the Kit dependency enables only `x11`, so test in an X11 session | Same as M1, recording both frameworks separately |
  | M4 | All three platforms | Display scaling 200% (macOS Retina; Windows 150% and 200%; Linux `GDK_SCALE=2`), repeating M1's input and cross-block drag selection, and check whether the caret, selection rectangle and candidate window align | Description of deviations and screenshots |
  | M5 | All three platforms | `cargo run -p rich-text --example large_document --release`; after it settles, record `open_ms` and `first_frame_ms`; scroll continuously for 10 seconds and record the frame interval p95; type 20 characters continuously in the last paragraph and record the input latency p95; scroll to both long tables and edit once in each | Device model, operating system, the four values |
  | M6 | All three platforms (VoiceOver; Narrator and NVDA; Orca) | Enter the editor with the keyboard and read out the focus and current paragraph; move with Tab and arrow keys in a complex table and confirm that cell content and row and column positions are announced; select text and confirm the selection is announced; toggle a task checkbox and confirm the state is announced | Whether each item is announced, and what is not |
- **Cautions and pitfalls**
  - Examples are development tools and do not ship with the application; the English status words in the window title do not enter the `ui` i18n key table.
  - Performance measurement uses `--release`, which is the permitted scenario for performance measurement; other verification uses debug builds.
  - Platforms not covered by manual acceptance must be stated as "not accepted" with the reason in the PR description, never written as passed.
- **Logging and i18n** Examples log `tracing::error!` only when opening the window fails. No i18n (see above).
- **Tests** Run all commands in section 7; manual steps M1–M6.
- **Done criteria** `cargo build -p rich-text --examples` succeeds; all section 7 commands produce the expected output; the record table of M1–M6 is filled in or the reason for not accepting is noted.

## 7. Final acceptance

Run at the repository root; expected results are below:

| Command | Expected |
|---|---|
| `cargo fmt --check` | No output, exit code 0 |
| `cargo build -p rich-text` | Succeeds, no warnings |
| `cargo build -p rich-text --examples` | Succeeds |
| `cargo test -p rich-text` | All pass; unit tests and the four integration targets `editor`, `ime`, `interaction` and `table` all report results, with 89 passed in unit tests and 42 passed in integration tests (`editor` 12, `ime` 12, `interaction` 10, `table` 8) |
| `cargo clippy -p rich-text --all-targets -- --deny warnings` | No warnings, and no `expect(dead_code)` or `allow` suppression is permitted |
| `cargo metadata --format-version 1 --locked --no-deps \| jq -r '.packages[] \| select(.name == "rich-text") \| .dependencies[] \| select(.path != null) \| .name'` | Outputs only `theme` (proving no dependency on `crates/`, `types` or `logging`) |
| `cargo tree -p rich-text -e normal --prefix none --locked \| grep -E '^(logging\|types\|canvas\|workspace\|agent\|providers\|media\|local-models\|text\|connectors\|plugins\|scene\|previz\|app\|ui) v'` | No output |
| `cargo tree -p rich-text -e normal -i gpui-pre --locked` | Only one tree rooted at `gpui-pre v0.3.15` (the command errors when there are multiple versions) |
| `cargo tree -p rich-text -e normal -d --locked \| grep -E '^(gpui\|markdown\|html5ever\|markup5ever)'` | No output (only one GPUI and one of each parser) |
| `rg -n '//' library/rich-text/src library/rich-text/tests library/rich-text/examples \| rg -v 'https?://'` | No output (code has no comments) |

The rationale for choosing the Markdown parser and the legacy HTML parsing dependency is in [migration plan §3](../MIGRATION_PLAN.md#3-module-migration-and-dependency-selection) and [rich-text module spec › Allowed dependencies](../../architecture/modules/rich-text.md#allowed-dependencies).

## 8. Open questions

- **Fallback when the global theme is missing**: this package reads the global `AppTheme` every frame and falls back to the built-in theme when the global is missing; whether this fallback is needed is confirmed by the theme owner.
- **Editing inline HTML**: inline HTML in a Markdown paragraph or GFM cell (such as `<br>` or `<u>`) makes the whole top-level block opaque. Whether common inline tags should map to editable marks (and be converted to HTML blocks on write-back) needs a decision; currently `has_opaque_blocks` notifies the host.
- **Display of superscript and subscript**: the Kit's `TextMark` has no superscript or subscript; data and write-back are preserved, but the display is not raised or lowered. Whether that is acceptable, or should be completed once the Kit adds the capability.

## 9. Acceptance mapping

### 9.1 Spec acceptance items

| Spec acceptance item | Proof |
|---|---|
| Tables: edit legacy HTML tables with `rowspan`, `colspan`, multi-paragraph cells and headers not in the first row | `table::tests::legacy_table_parses_spans_headers_and_paragraphs`, `tests/table.rs::opens_legacy_table_in_rich_mode`, `editing_cell_rewrites_only_table_block` |
| Tables: selection | `tests/table.rs::cell_selection_is_rectangular_across_spans` |
| Tables: keyboard navigation | `tests/table.rs::tab_moves_between_cells_and_adds_row_at_end`, `tests/editor.rs::shift_arrow_extends_selection_across_blocks`, manual M6 |
| Tables: row and column insertion and deletion, merging, splitting | `table::tests::insert_and_delete_rows_and_columns_respect_spans`, `merge_and_split_cells`, `merge_rejects_partial_span_cover` (the host entry point is in open questions) |
| Tables: undo and redo | `tests/table.rs::table_edits_undo_and_redo` |
| Tables: structure after reopening | `tests/table.rs::written_table_reopens_with_same_structure`, `table::tests::written_table_reparses_to_same_grid` |
| Compact output of ordinary GFM tables | `markdown_writer::tests::gfm_table_writes_compact_rows`, `table::tests::gfm_table_stays_compact_until_merge` |
| Chinese input methods: automated start, update, cancel and commit | All cases in `tests/ime.rs`; `session::tests::composition_*` |
| Chinese input methods: real-window pinyin candidates, composition caret and post-commit undo on three platforms, high DPI | Manual M1–M4 |
| Task lists | `tests/interaction.rs::task_checkbox_click_toggles_and_undoes`, `editing::tests::toggle_task_flips_checked`, `markdown_writer::tests::lists_keep_marker_start_and_task_state`, `html::tests::legacy_task_list_html_is_editable` |
| Cross-block editing | `editing::tests::cross_block_selection_delete_merges_endpoints`, `tests/editor.rs::shift_arrow_extends_selection_across_blocks` |
| Undo | `session::tests::*undo*`, `tests/editor.rs::undo_to_original_emits_changed_and_clears_edited_source`, `tests/ime.rs::composition_commit_forms_one_undo_step` |
| Find and replace | All cases in `search::tests` (the host entry point is in open questions) |
| Text and image paste | `tests/interaction.rs::paste_*` (image and file handoff is in open questions) |
| Asset path authorization | `tests/interaction.rs::images_render_as_placeholder_and_emit_image_requested_once` (the control does not load images; the hand-back interface is in open questions) |
| Relative links | `tests/interaction.rs::secondary_click_on_link_emits_link_activated` (the event carries the raw relative address, resolved by the host) |
| Source mode | `tests/editor.rs::open_refuses_unparseable_html_table` and the `UnsupportedStructure` branch before task 11; the host switching is accepted in `ui` |
| Identical original bytes when nobody edits | `parse::tests::unedited_fixtures_reassemble_to_identical_bytes`, `tests/editor.rs::opening_without_edits_reports_no_edited_source`, `tests/table.rs::unedited_legacy_table_round_trips_bytes` |
| Complex tables and image paths unchanged after editing an ordinary paragraph | `markdown_writer::tests::editing_one_paragraph_keeps_other_blocks_byte_identical`, `tests/table.rs::editing_cell_rewrites_only_table_block` |
| Performance: first layout, scrolling and input latency for a 100,000-character document and long tables | Manual M5 |
| Accessibility: keyboard and screen reader verification of table navigation and selection reading | Manual M6; `tests/editor.rs::editor_root_exposes_multiline_text_role` |

### 9.2 Done criteria ([independent delivery](../AGENTS.md#completion-conditions-delivered-in-isolation))

| Condition | Proof |
|---|---|
| 1. The contract in the module document matches the code | Review that the public items of `src/contracts.rs` and `src/editor.rs` are identical item by item to the [spec contract](../../architecture/modules/rich-text.md#contracts); the extra `Focusable` is in open questions |
| 2. `cargo fmt --check`, `cargo clippy -p rich-text --all-targets -- --deny warnings` and `cargo test -p rich-text` pass | The corresponding commands in section 7 |
| 3. Acceptance items pass, including legacy data round trips and comparison with `master` behavior | The 9.1 table; the fixtures are copies of `master:README.md`, `master:docs/readme.md` and `master:packages/skills/workflow/references/methods/assetDesign.md` plus samples constructed from `serializeBlocks` |
| 4. Dependency edges follow the rules | The `cargo metadata` command and the three `cargo tree` commands in section 7 |
| 5. Cancellation, failure and progress paths are covered | Cancellation: `composition_cancel_*`; failure: `failed_serialization_rolls_back`, `open_refuses_unparseable_html_table`, `replace_rejects_stale_matches` and the read-only cases; progress: the spec states the control has no long tasks, so not applicable |
| 6. Open questions are listed truthfully and skipped tests are explained | Section 8; platforms not covered by manual M1–M6 are noted in the PR |
| 7. The scope check passes | The control sits inside the desktop application, has no tenants and does not access the network: image sources are fixed to placeholders and links only emit events, as proven by `images_render_as_placeholder_and_emit_image_requested_once` and `secondary_click_on_link_emits_link_activated` |
