# Documents and Scripts

Openflow stores scripts, shot tables, lore bibles, and production notes as standard Markdown files under `docs/*.md`. The integrated Document Editor combines rich-text editing, live `@{...}` semantic references, complex tables, and shot-to-script sync with the Canvas.

## Editor Modes (`Rich text`, `Source`, `Preview`)

Open any Markdown file from the `Files` or `Library` tab to edit it in `Document` or `Split` center mode. Switch between three synchronized views from the document toolbar:

| Mode | Purpose |
| :--- | :--- |
| `Rich text` | WYSIWYG editing with formatted headings, inline marks, lists, interactive `@` reference pills, and visual table editing. |
| `Source` | Editable raw Markdown and YAML front matter with monospace Markdown highlighting; edits are written back to the rich-text buffer when you switch to `Rich text`, and the `@` picker and drag-and-drop still work here. If a file contains structures unsupported by the rich-text editor, Openflow displays `Rich text editing is unavailable for this document; use the source view.`. |
| `Preview` | Read the rendered document with media and resolved reference names. Names refresh when the project index changes; unresolved references are marked `Invalid reference <address>` instead of plain text. Use `Source` to see the original references. |

![Openflow Document Editor in Rich Text Mode](../assets/screenshots/en/document-editor.png)

Switch to `Source` mode whenever you want to inspect or edit YAML front matter, explicit `{#anchor}` section identifiers, or raw `@{...}` semantic references directly:

![Document Editor in Source Mode](../assets/screenshots/en/document-source-mode.png)

Switch to `Preview` mode for a clean, read-only rendered view of your script, storyboard table, and reference syntax:

![Document Editor in Preview Mode](../assets/screenshots/en/document-preview-mode.png)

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

Type `@` to open `Insert reference` at the caret.

![Document @ Reference Picker](../assets/screenshots/en/document-reference-picker.png)

### Picker Navigation

The keyboard hint bar changes with the highlighted row and shows keycaps for each available shortcut; at the root it shows `↑↓` preview, `/` or `→` expand, `#` selector, `Enter` insert, and `Esc` close. Each hint is its own item, so narrow popovers wrap between shortcuts without leaving stray separators.

- Type a name, ID, alias, or Pinyin query to filter across `Entity`, `Variant`, `Document`, `Section`, `Media`, and `Selector` entries. A bare `@` or `@{` lists root symbols; starting a query also searches nested variants, media, and sections, ranking root matches first and showing the parent path on nested results. Documents are global scope, so the document editor never offers generation nodes.
- Press `/` or `→`, or click the trailing chevron button on a row with children, to browse its variants, media entries, or document sections.
- Press `#` to open the selector list (`Name`, `Summary`, `Description`, `Image`, `Output`, `First frame`, `Last frame`, and the selector syntax accepted by the target). Selector rows show a localized description of what they extract.
- Press `Enter` or `Tab` to insert the formatted `@{...}` reference as an interactive inline pill.
- Press `←` when the filter after the last `/` or `#` is empty, or click `Back` / the breadcrumb, to step back one level.
- Immediately after a closed chip such as `@{linxiao}`, type `/` or `#` to reopen the picker at that reference. Press `Esc` to restore the original closed `@{...}` chip instead of leaving incomplete text behind.

### Working with Inline Reference Pills

Resolved references render as interactive pills in `Rich text` and as resolved names in `Preview`.

- Click a reference chip in `Rich text` to see its resolved name, address and any diagnostics.
- Choose `Jump to definition` to open the target.
- **Edit inline**: Adjust `Variant`, `Media`, or `Selector` directly on the pill (`Tab switches fields · arrows choose · Enter applies`).
- **Invalid references**: Broken or unresolved references are marked explicitly — invalid pills in `Rich text` show the invalid state, and `Preview` shows bold `Invalid reference <address>` text — so you can fix or relink them immediately.

## Inserting Assets

Click `Insert asset…` in the document toolbar — or in the `More actions` menu when the toolbar is narrow — to open the asset picker and insert a project image, video, or audio asset at the cursor as a canonical media reference such as `@{media:imports/ref.png}`. Filter the list by name or path, select an asset, and click `Insert`. Inserting is available in `Rich text` and `Source`; in `Preview` the action is disabled with a tooltip.

## Saving and Disk Conflict Resolution

The tab shows the filename. The compact toolbar shows `Save` only when the document is loaded, has unsaved edits and has no disk conflict.

If the AI Assistant or an external tool modifies the file on disk while you have unsaved edits in the editor, Openflow displays a conflict banner (`This file changed on disk. Saving is paused until you reload or overwrite it.`) with three safe recovery actions:

- **`Reload`**: Discards your unsaved editor changes and loads the latest disk version.
- **`Save copy…`**: Saves your current editor buffer to a new file so neither version is lost.
- **`Overwrite…`**: Confirms replacing the file on disk with your editor buffer.

## Outline Tab

Open the `Outline` tab in the Workspace left panel to view a live hierarchical list of all `H1`–`H6` headings in the active document. Click any heading to jump straight to that section. If a document has no headings, the panel displays `No headings in this document`.

## Workspace Search and Replace

Click the magnifying glass in the title bar and enter literal text. Optionally select `Match case`, then press `Enter` or click `Search`. Changing the query or case setting clears the previous results. Search again to continue.

Review the matches grouped by file. Enter the replacement text or leave it empty to delete the matches. Uncheck files you want to skip, then verify the match and file counts on the replace button before clicking it. Files that exceed the match display limit are excluded.

## Script-Canvas Sync

Script-to-canvas links point from shots to scripts. A generation node references a script section or document root in its `<prompt>` or `<inputs>` with the standard `@{...}` syntax, for example `@{ep01-script/s01}` for an anchored section or `@{ep01-script}` for the whole document. **Script-Canvas Sync** reverse-indexes those links from the semantic snapshot:

- In `Split` mode or via Creative Studio's `Script-Canvas Sync` panel, Openflow indexes every document root and anchored section that a shot references (`N linked segments`). Headings without an explicit `{#anchor}` cannot be targeted by a section reference.
- Moving the cursor through a script highlights the shot nodes on the currently open canvas that reference the current section; legacy Global shot nodes are highlighted only while mounted on that canvas. Click a `Focus shot · <name>` chip (hover to see the raw node ID) to pan and focus the corresponding shot on the Canvas.
- A document-side `@{shot}` reference is not a link. It is diagnosed as outside the current scope (or missing after the node moves), and clicking its reference chip offers `Link from the shot instead` in the reference popover: Openflow removes the reference from the document and appends the matching section reference to the shot's `<prompt>` unless the shot already references that section.
- A document or section used by a canvas generation node also appears as a derived card in the left reference rail; clicking it opens the document in the Inspector. Dragging a document or section from the `Library` onto empty canvas creates a text generation node with a prompt reference `@{<address>}`.

---

[← Previous: Canvas and Generation](04-canvas-and-generation.md) | [Index](README.md) | [Next: AI Assistant, Skills, and Templates →](06-ai-assistant-skills-and-templates.md)
