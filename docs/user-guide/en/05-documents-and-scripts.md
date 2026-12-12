# Documents and Scripts

Openflow stores scripts, shot tables, lore bibles, and production notes as standard Markdown files under `docs/*.md`. The integrated Document Editor combines rich-text editing, live `@{...}` semantic references, complex tables, and bidirectional syncing with the Canvas.

## Editor Modes (`Rich text`, `Source`, `Preview`)

Open any Markdown file from the `Files` or `Library` tab to edit it in `Document` or `Split` center mode. Switch between three synchronized views from the document toolbar:

| Mode | Purpose |
| :--- | :--- |
| `Rich text` | WYSIWYG editing with formatted headings, inline marks, lists, interactive `@` reference pills, and visual table editing. |
| `Source` | Raw Markdown and YAML front matter view for direct syntax editing. If a file contains structures unsupported by the rich-text editor, Openflow displays `Rich text editing is unavailable for this document; use the source view.`. |
| `Preview` | Clean read-only rendered view of the document with resolved media previews. |

> **[Screenshot Placeholder: `document-editor`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/document-editor.png`
> - **Capture method:** `cargo run -p ui --example ui_snapshot -- --routes document --locale en --modes light --size 1280x800`
> - **What to show:** The Document Editor in Rich text mode at 1280×800 showing the Rich text / Source / Preview switcher, Save and Insert asset actions, formatted screenplay headings, inline semantic reference pills, a storyboard table, and the Outline tab in the left panel.
> - **Replace this block with:** `![Openflow Document Editor](../assets/screenshots/en/document-editor.png)`

## Document Kinds and YAML Front Matter

Documents under `docs/*.md` can declare a semantic **document kind** and metadata in YAML front matter at the top of the file:

```yaml
---
id: ep01-script
title: Episode 1 — Rainy Inn
kind: script
---
```

Supported document kinds:

| Kind | Typical Content |
| :--- | :--- |
| `script` | Screenplay scenes, action lines, and character dialogue |
| `storyboard` | Shot breakdown tables linking framing, camera motion, audio, and `@{...}` asset references |
| `lore` | World-building, timelines, factions, and continuity bibles |
| `notes` | Production checklists, meeting notes, and scratchpads |

## Formatting and Complex Tables

The `Rich text` editor supports full structured writing with native CJK IME composition support:

- **Headings**: Levels `H1` through `H6` (indexed automatically into the left-panel `Outline` tab).
- **Inline marks**: Bold (`Cmd/Ctrl+B`), italic, strikethrough, inline code, and links.
- **Blocks & lists**: Bullet lists, ordered lists, interactive task lists, blockquotes, fenced code blocks, and text alignment controls.
- **Complex tables**: Insert tables for shot lists or dialogue breakdowns, then add or delete rows and columns and merge or split cells directly in the editor.

## The `@` Reference Picker and Inline Pills

Type `@` anywhere in a document to open the **Insert reference** picker.

> **[Screenshot Placeholder: `document-reference-picker`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/document-reference-picker.png`
> - **Capture method:** `cargo run -p ui --example ui_snapshot -- --routes document-reference-picker --locale en --modes light --size 1280x800`
> - **What to show:** The Document Editor with the @ Insert reference popup open, showing categorized project references (Entity, Variant, Document, Section, Generation, Media, Selector), preview pane, and keyboard hint bar.
> - **Replace this block with:** `![Document @ Reference Picker](../assets/screenshots/en/document-reference-picker.png)`

### Picker Navigation

Use the keyboard hint bar (`↑↓ preview · / members · # selector · Enter insert · Esc close`):

- Type a name, ID, alias, or Pinyin query to filter across `Entity`, `Variant`, `Document`, `Section`, `Generation`, `Media`, `Selector`, and `Time marker` entries.
- Type `/` after an object to browse its variants, media entries, or document sections.
- Type `#` to attach a selector (`Name`, `Summary`, `Description`, `Image`, `Output`, `First frame`, `Last frame`, `Frame at <time>`, `Frame <index>`, or `Frame at <ratio>`).
- Press `Enter` to insert the formatted `@{...}` reference as an interactive inline pill.

### Working with Inline Reference Pills

- **Inspect**: Hover or click a pill to open the `Reference` details popover showing its resolved preview and metadata.
- **Go to definition**: Click `Jump to definition` in the popover to open the referenced entity, node, or document section directly.
- **Edit inline**: Adjust `Variant`, `Media`, or `Selector` directly on the pill (`Tab switches fields · arrows choose · Enter applies`).
- **Invalid references**: Broken references highlight inline (`Invalid reference <address>`) so you can fix or relink them immediately.

## Inserting Assets

Click `Insert asset…` in the document toolbar (or under `More actions`) to embed an image or media file from your project into the document at the cursor position.

## Saving and Disk Conflict Resolution

The document toolbar displays live save state (`Saved`, `Unsaved changes`, `Loading document…`, `Loaded version from disk`, or `Saved a copy`) alongside the `Save` button.

If the AI Assistant or an external tool modifies the file on disk while you have unsaved edits in the editor, Openflow displays a conflict banner (`This file changed on disk. Saving is paused until you reload or overwrite it.`) with three safe recovery actions:

- **`Reload`**: Discards your unsaved editor changes and loads the latest disk version.
- **`Save copy…`**: Saves your current editor buffer to a new file so neither version is lost.
- **`Overwrite…`**: Confirms replacing the file on disk with your editor buffer.

## Outline Tab

Open the `Outline` tab in the Workspace left panel to view a live hierarchical list of all `H1`–`H6` headings in the active document. Click any heading to jump straight to that section. If a document has no headings, the panel displays `No headings in this document`.

## Workspace Search and Replace

Open **Workspace search** from the Command Palette (`Search project files`) to search and replace across every text document in the project:

- **Search input**: Enter a literal search query (`Search text (literal match)`) and optionally toggle `Match case`.
- **`Displayed` vs `Source` mode**: Search against rendered display text (matching resolved labels as shown to readers) or raw Markdown `Source` (including front matter and `@{...}` syntax).
- **Safe batch replace**: Enter replacement text (`Replace with (empty to delete)`), click `Preview replace` to review affected files and match counts (`N matches in M files`), uncheck any files you want to skip, and click `Replace selected files` (use `Stop remaining` to halt a long batch). Files exceeding the single-file display cap are automatically excluded from automated replace (`Matches in this file exceed the display limit and are excluded from replace.`).

## Script-Canvas Bidirectional Sync

When scripts and storyboard documents reference shot generation nodes (or when shot nodes reference script sections), **Script-Canvas Sync** keeps both surfaces linked:

- In `Split` mode or via Creative Studio's `Script-Canvas Sync` panel, Openflow indexes every linked script segment (`N linked segments`).
- Click `Focus Shot` on any linked segment to pan and focus the corresponding generation node on the Canvas, or jump back from a canvas shot card to its script definition.

---

[← Previous: Canvas and Generation](04-canvas-and-generation.md) | [Index](README.md) | [Next: AI Assistant, Skills, and Templates →](06-ai-assistant-skills-and-templates.md)
