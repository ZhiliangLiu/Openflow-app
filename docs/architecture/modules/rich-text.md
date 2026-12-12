# `rich-text`

> Priority: P2 (track D)　Owning agent: unassigned　Type: library (custom control)　Location: `library/rich-text/`

## Responsibilities

Provide rich text editing interactions for documents and text nodes, including input methods, cross-block selection, local undo, task lists, find and replace, plain tables and complex tables. This package is the custom-built GPUI rich text editor control, shared by the `ui` document view and canvas text nodes.

## master reference

Paths are relative to the repository root; view them with `git show master:<path>`.

| Path | Content | Keep | Drop |
|---|---|---|---|
| `markdownExtensions`, `needsHtml`, `serializeBlocks` in `packages/ext/md/src/markdownExtensions.ts` | Tiptap extensions and hybrid HTML write-back | Task lists, find and replace, row/column spanning, multiple paragraphs per cell, header rows other than the first, and underline, highlight, superscript/subscript and alignment | Tiptap, ProseMirror |
| `setMode`, `editTable`, `openSearch`, `queueImages` in `packages/ext/md/src/index.vue` | Toolbar, source and rich text switching, table editing, image paste and drop | Editing behavior, keeping the edit buffer across switches, image persistence authorized by the host | Vue and DOM events |
| `rebuild`, `run`, `updateSource` in `packages/nodes/textNode/src/markdownEditor.vue`; `packages/nodes/textNode/src/markdownPreview.vue` | Canvas text node editing and preview | Text node toolbar, read-only state, source mode, relative references | Vue node views |
| `createDocumentSession` in `apps/web/src/pages/workspace/panels/document/documentSession.ts` | Document session, drafts and disk revision numbers | Saving is bound to the file opened at open time; dirty state, errors and conflicts go to `app` | Legacy extension loading and Vue state |

## Boundaries (what this does not do)

- Disk revisions, storage paths, raw bytes and encodings belong to [text](text.md), `app` and `workspace`.
- GPUI Kit `Editor` is used for source and `TextView` for preview, see [ui](ui.md). The toolbar, status hints and copy are provided by `ui`.
- Rich text undo applies only to the current document edit buffer. Canvas commands and undo are owned by [canvas](canvas.md).
- The control hands links, images and pasted files to the host for authorization; the library receives only data given by the host and never reads the workspace or loads remote resources directly.

## Allowed dependencies

The internal dependency is [theme](theme.md), which provides tokens for body text, links, selections and code blocks. No third-party rich text editor is used; see [migration plan §3.3](../../migration/MIGRATION_PLAN.md#33-reference-projects-for-in-house-controls) for the reference-project and license rules.

| Purpose | Choice | Notes |
|---|---|---|
| GPUI and components | Share the GPUI Kit and GPUI source with [ui](ui.md) | The control and `ui` exchange `Entity`, `Window` and `App` types from the same source |
| Logging | `tracing` | Logs only structural degradation and operation categories |
| Markdown parsing | `markdown` 1.0.0 | mdast with byte offsets, supports GFM tables and task lists; already a `gpui-base` dependency, and block boundaries match `TextView` preview. See [migration plan §3](../../migration/MIGRATION_PLAN.md#3-module-migration-and-dependency-selection) for the choice |
| Legacy HTML parsing | `html5ever` 0.27 | Parses legacy hybrid HTML blocks and tables; already a `gpui-base` dependency |
| HTML DOM | `markup5ever_rcdom` 0.3 | DOM tree for `html5ever`; already a `gpui-base` dependency |
| Grapheme and word boundaries | `unicode-segmentation` | Cursor movement, deletion and word selection; already a `gpui-base` dependency |

## Design

### Implementation reference

The editor is custom-built. Block editing, cross-block selection and input methods can reference an implementation built on the GPUI Kit editor host interface, and the lossless block model of Tiptap JSON can reference a document core that does not depend on GPUI, see [migration plan §3.3](../../migration/MIGRATION_PLAN.md#33-reference-projects-for-in-house-controls). Plain Markdown tables only prove the plain table path; complex HTML tables, source range preservation and long table performance are separate acceptance items.

### Source and edit state

Semantic references follow [reference source and interface presentation](project-model.md#reference-source-and-interface-presentation). The host provides atomic inline decorations for the current buffer revision; rich text and prompt input share range hits, selection expansion, single-delete, IME and undo semantics. Switching to source removes or restores the decorations and still uses the same buffer.

The editor accepts only already-decoded source text. Saving produces bytes in the original encoding in `text`, and `app` saves by disk revision number. Opening, previewing, switching modes and IME pre-editing do not mark the document as changed. After an actual edit, the result is written back as a confirmable source block range, preserving unchanged hybrid HTML, image addresses and line breaks. Structures that cannot be edited faithfully keep their original text and the UI prompts to switch to source; this fallback still counts as a rich text compatibility gap. Images show a placeholder by default and are displayed after the host provides an authorized resource.

A valid inline `<br>` maps to a line break and `<u>…</u>` maps to underline. Editable text inside the paragraph is kept; when unmodified the tag's original text is kept, and after a structural change inline tags are still written. Other HTML that cannot be mapped faithfully is kept through `has_opaque_blocks`; a common line break or underline must not make a whole table cell uneditable.

### IME, layout and accessibility

Platform acceptance covers input composition, candidate window placement, cancel, replace and commit; the composition process only updates the display, and the actual commit forms one undo step. Measure first layout of long documents and long tables, scroll frame time and input-to-paint latency. Verify that table cells are keyboard accessible and that screen readers can read focus and content. Nested elements and table cells must expose roles and content to assistive technologies, measured on all three platforms.

## Contracts

The following is the minimal interface sketch of the control.

### Provided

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
    pub fn reference_bounds(&self, source: &str) -> Option<Bounds<Pixels>>;
    pub fn reference_bounds_at_selection(&self) -> Option<Bounds<Pixels>>;
    pub fn track_reference(&mut self, source: &str, cx: &mut Context<Self>) -> Option<ReferenceBounds>;
    pub fn clear_tracked_reference(&mut self, cx: &mut Context<Self>);
    pub fn focus_reference(&mut self, source: &str, window: &mut Window, cx: &mut Context<Self>) -> bool;
    pub fn focus_reference_without_reveal(&mut self, source: &str, window: &mut Window, cx: &mut Context<Self>) -> bool;
}

#[non_exhaustive]
pub struct ReferenceBounds { }
impl ReferenceBounds {
    pub fn get(&self) -> Option<Bounds<Pixels>>;
    pub fn is_measured(&self) -> bool;
    pub fn on_change(&self, listener: impl Fn(&mut App) + 'static);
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

`open` returns `UnsupportedStructure` when the editor encounters a structure it cannot edit faithfully, and the host then uses the source editor. `Changed` means an edit change has been committed; `edited_source` provides only the result of a successfully finished edit and is empty when the edit has been reverted to the original content. The read-only state preserves selection, browsing and copying.

`has_opaque_blocks` is true when the document contains read-only verbatim blocks, and the host uses it to prompt that source can be switched to. `execute` is the command entry shared by the toolbar, menus and shortcuts; a `Table` command applies to the table at the cursor. Find and replace are driven by the host. The search covers displayed text by default and can be switched to source text. Replacement skips reference ranges and reports the number skipped; the remaining replacements enter the undo stack as a single edit command. `provide_image` returns an image authorized by the host to the control, and `source` matches the address carried by `ImageRequested`.

`reference_bounds` and `reference_bounds_at_selection` report the on-screen rectangle of a decorated reference from the last prepaint, in window pixels; the selection variant stays on the clicked occurrence when the same source repeats. `track_reference` selects one occurrence as the live anchor for an open overlay and returns a `ReferenceBounds` handle. During every prepaint the editor writes the occurrence's current bounds into that handle, or `None` when the occurrence no longer exists or no part of it intersects the editor's visible area. `on_change` installs one listener that runs whenever those bounds change. A handle that has not been measured yet reports `is_measured` as false, so an overlay can wait for the first layout instead of closing on the initial absent bounds. The tracking lookup only runs while a reference is tracked, so a closed overlay costs nothing per frame. `clear_tracked_reference` stops the updates when the overlay closes. `focus_reference` restores the selection and scrolls it into view; `focus_reference_without_reveal` restores the selection and focus without moving the scroll position, for an overlay that closed because its chip left the viewport.

### Required ports

No cross-module Rust ports. The host interprets links, images and paste/drop events, and returns authorized images through `provide_image` and completes insertion through `execute(InsertText/InsertMarkdown/InsertImage)`.

### Events and errors

The control returns `UnsupportedStructure`, `InvalidEdit` and `ReadOnly`. A failed command keeps the edit buffer and selection; `ui` maps errors that must be shown to localized copy. The host returns image loading results through `provide_image`. The control has no long-running tasks of its own.

### Data formats

The persistence format is defined in [text](text.md). The editor's block tree, selection and undo stack are transient state.

### Concurrency and threading

GPUI edit state and events are used on the foreground thread. The host reads or decodes images and prepares large documents in the background and returns the resources to the foreground when done; closing the editor cancels subscriptions and requests for unused resources.

### Stability

Events and errors are non-exhaustive enums. The contract is finalized through host integration verification.

## Requirements for other modules

- `ui` installs shortcuts, records input state, implements the toolbar and find interface, and calls `app` to save and open resources.
- `text` owns raw bytes and encoding rules; the host updates documents only with results of actual edits.
- Logs keep structural degradation or operation categories, and high-frequency counts use `trace`. Logging original text, search text, links and image data is forbidden.

## Acceptance and tests

The acceptance items follow. Run `cargo test -p rich-text`; host integration is accepted in `ui` and data round trips are accepted in [text](text.md).

- **Tables**: Edit legacy HTML tables containing `rowspan`, `colspan`, multiple paragraphs per cell and header rows other than the first. Check selection, keyboard navigation, row and column insertion and removal, merge, split, undo and redo, and the structure after reopening. Verify compact output for plain GFM tables separately.
- **Semantic references.** Compare the source and selection before and after decoration; verify keyboard navigation and atomic deletion, IME, clipboard round trips with private formats, source switching, replacement skipping references, read-only and accessibility behavior, and measure per-key input latency.
- **Chinese input methods**: Automated verification of start, update, cancel and commit, then verification in real windows on macOS, Windows and Linux (IBus or Fcitx) of Pinyin candidates, composition cursor, undo after commit and high DPI.
- **Behavior and data**: Task lists, cross-block editing, undo, find and replace, image and text paste, asset path authorization, relative links and source mode. Without manual edits the original bytes are identical; after changing one plain paragraph the existing complex tables and image paths remain identical.
- **Performance and accessibility**: Measure first layout, scrolling and input latency for a 100,000-character document and long tables in a real window. Manually verify table navigation and selection reading with the keyboard and the system screen reader.

## Open questions

None.
