# Documents and Scripts

Openflow stores scripts, shot tables, lore bibles, and production notes as standard Markdown files under `docs/*.md`. The integrated Document Editor combines rich-text editing, live `@{...}` semantic references, complex tables, and document references in text generation prompts.

## Editor Modes (`Rich text`, `Source`, `Preview`)

Open any Markdown file from the `Files` or `Library` tab to edit it in `Document` or `Split` center mode. Switch between three synchronized views from the document toolbar:

| Mode | Purpose |
| :--- | :--- |
| `Rich text` | WYSIWYG editing with formatted headings, inline marks, lists, interactive `@` reference pills, and visual table editing. |
| `Source` | Editable raw Markdown and YAML front matter in a monospace editor with a line-number gutter and a visible focus ring; edits are written back to the rich-text buffer when you switch to `Rich text`, and the `@` picker and drag-and-drop still work here. If a file contains structures unsupported by the rich-text editor, Openflow displays `Rich text editing is unavailable for this document; use the source view.`. |
| `Preview` | Read the rendered document in a centered reading column with media and resolved reference names. Names refresh when the project index changes; unresolved references are marked `Invalid reference <address>` instead of plain text. Use `Source` to see the original references. |

Documents larger than 512 KB open directly in `Source` mode without Markdown syntax highlighting to stay responsive, and can still be switched to `Rich text` manually if needed.

In narrow split panes, the toolbar keeps the active mode in a selector. Open `More actions` to reach the mode list and any applicable `Insert asset…`, `Save`, `Save copy…`, or `Overwrite…` actions that do not fit; choosing `Overwrite…` from the menu opens the same overwrite confirmation first.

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
kind: script
name: Episode 1 — Rainy Inn
---
```

Supported document kinds:

| Kind | Typical Content |
| :--- | :--- |
| `script` | Screenplay scenes, action lines, and character dialogue |
| `storyboard` | Shot breakdown tables: which clip each shot belongs to, how it joins the one before, what the viewer has to understand, camera, opening and ending state, audio, and `@{...}` asset references |
| `lore` | World-building, timelines, factions, and continuity bibles |
| `notes` | Production checklists, meeting notes, and scratchpads |
| `source` | The original text of an imported novel, one chapter per document under `docs/source/` (see [Importing a Novel as Source Documents](#importing-a-novel-as-source-documents)) |

## Importing a Novel as Source Documents

To adapt a novel, add it to the project as one UTF-8 `.txt` or `.md` file of up to 20 MiB and ask the Assistant to import it, for example "import `novel.txt` as source, title Rainy Inn". The Assistant uses its `import_novel_source` tool, which copies the text without rewriting it. You can also paste a short passage into the chat.

### Chapter Splitting

Each chapter becomes one `source` document, such as `docs/source/rainy-inn-ch001.md`. A chapter starts at a line of its own in one of these forms:

| Form | Examples |
| :--- | :--- |
| Chinese headings | `第十二章 夜谈`, `第3回`, `楔子`, `序章`, `引子`, `前言`, `尾声`, `番外` |
| English headings | `Chapter 12`, `Chapter IV: The Inn`, `Prologue`, `Epilogue` |
| Markdown headings | `# Title` and `## Title`, outside fenced code blocks |

- Text before the first heading is kept in a document numbered `ch000`.
- A chapter over the size limit, 180 KB unless you ask for another value between 16 KB and 240 KB, is split between paragraphs into `-p1`, `-p2`, and so on. A novel without headings is split the same way.
- A heading with no text below it, such as a volume title, is kept at the start of the next chapter.
- Spaces and tabs at the start and end of lines are removed. Characters in the novel that would open a heading, code block, HTML block, or `@{...}` reference get a backslash in the file, so they stay plain text and cannot break the document.

The import never overwrites a file or reuses an ID that is already in the project; choose another ID prefix to import a second version. Undoing an Assistant turn does not remove imported documents. If you stop an import midway, the chapters already written stay in the project without an index; delete them before importing again, or use another prefix. A novel with so many chapters that its index would exceed 250 KB is refused; import it volume by volume.

### Source Lines and Anchors

Every imported document opens with its position in the original file, for example `Source lines: 1–142`. Below that, paragraphs are grouped by six under headings with anchors, for example `### Paragraph 7–12 {#p07}`. The anchor is the number of the first paragraph in the group, so scripts, outlines, and continuity events can point to the exact passage they come from, such as `@{rainy-inn-ch001/p07}`.

### Coverage Index

The import also creates `docs/source/<prefix>-index.md`, a `notes` document with one row per source document: its reference, title, source lines, character count, and coverage. Every row starts as `unread`. The Assistant changes a row to `read` after reading that document, and you can edit the table yourself. Check that no row is `unread` before you approve an episode outline; Openflow does not check this for you.

## Formatting and Complex Tables

The `Rich text` editor supports full structured writing with native CJK IME composition support:

- **Headings**: Levels `H1` through `H6` (indexed automatically into the left-panel `Outline` tab).
- **Inline marks**: Bold (`Cmd/Ctrl+B`), italic, strikethrough, inline code, and links.
- **Blocks & lists**: Bullet lists, ordered lists, interactive task lists, blockquotes, fenced code blocks, and text alignment controls.
- **Complex tables**: Insert tables for shot lists or dialogue breakdowns, then add or delete rows and columns and merge or split cells directly in the editor.

### Storyboard Table Columns

The built-in `Storyboard table` template and the Assistant use the same 11 columns, in this order:

| Column | What to write |
| :--- | :--- |
| `镜号` (shot number) | The shot, for example `S01` |
| `片段/生成方式` (clip / input mode) | The video node ID and how the clip is generated, for example `shot02 / 首帧`. Rows with the same node ID are shots of one clip, made in one generation. Modes: `文生` (text only), `首帧` (first frame), `首尾帧` (first and last frame), `参考图` (reference images), `参考视频` (reference video) |
| `时长` (duration) | Seconds of this shot; the rows of one clip add up to the length of its video node |
| `接上一镜` (join) | How the shot follows the one before: `接着演`, `切镜头`, or `跳时间` (see [Standalone Creative Skills](06-ai-assistant-skills-and-templates.md#standalone-creative-skills)) |
| `画面任务` (viewing task) | What the viewer has to understand, at most 15 characters. Mark an opening hook with `开场钩子` and an episode-end cliffhanger with `集尾断点`. This is a note for you and is not copied into the video prompt |
| `镜头` (camera) | Shot size and angle, then the movement, for example `中景/侧面 · 固定` |
| `开始状态` (opening state) | Position, facing, hands, and contact of each person in the first second |
| `画面与动作` (picture and action) | What visibly happens |
| `结束状态` (ending state) | The same facts in the last second; the next shot opens from them |
| `台词/声音` (dialogue / sound) | Spoken lines in their original language, or ambient sound |
| `关联资产` (assets) | `@{...}` references to the Library |

Above each scene's table, the template has a short scene header: visual strategy, space (landmarks, key light, camera side), the characters, places, and props the scene shares with their exact variants, and rhythm. Fill it in before the rows, and start a new header and table for the next scene.

Write the node ID as plain text: documents cannot reference generation nodes. A table with other columns still opens and can be edited; ask the Assistant to convert it when you want the new layout.

## Continuity State Ledger

The Assistant can record how characters, props, and places change across scenes in `continuity/events.jsonl` and use that record to answer continuity questions. Ask in the chat, for example "record the state changes in scene 1-3", "what does Lin Xiao know on day 3?", "what is affected if I change her costume?", or "check continuity".

### Append-Only Events

Each line of the ledger is one event. The Assistant records events with a tool that only adds lines, and its file editing tools and sandboxed shell commands cannot change, move, or delete the ledger. To correct a wrong value, the Assistant adds a `clear` event for the same point of the same scene and then the right event; the old line stays. Undoing an Assistant turn does not remove recorded events. An event belongs to a script scene, not to a shot, and records one of five attributes:

| Attribute | What it records |
| :--- | :--- |
| `appearance_variant` | The variant a character or prop appears in |
| `injury` | An injury and the body part it affects |
| `held_item` | An item someone gains, holds, or loses |
| `knowledge` | A fact a character learns |
| `location_state` | The state of a place, such as damage or lighting |

- **Story time and broadcast order** are separate fields. States are replayed in story time, so a flashback shown in episode 7 does not overwrite the present-day state. Write story times so that they sort as text, for example `day03-20:00`.
- **Status** is `proposal`, `confirmed`, or `realized` (visible in adopted footage). Proposals are left out of answers and checks unless you ask to include them.
- **Confirming coverage**: when a scene was inspected and nothing changed, the Assistant records a `confirm_coverage` event, so the scene counts as checked.

### State and Information Gaps

For any story time, the Assistant replays the ledger into a read-only view of each entity's appearance, injuries, held items, knowledge, and location state. From the `knowledge` events it also derives who knows each fact and who does not, among the entities in the record; places, props, and styles are not listed as unaware. The view is calculated from the ledger for every answer and is never saved, so it cannot drift from the record. It also lists the script scenes that have no record up to that time.

### Impact of a Change

Before you change an entity, generation node, or document, ask what the change reaches. The Assistant follows references through generation nodes, scripts, and storyboard rows, and groups the result by what each place reads:

| Group | Affected by |
| :--- | :--- |
| `desc_or_anchor` | A change of text, read through selectors such as `#desc` or `#anchor` |
| `media_image` | A change of image or generated output, read through selectors such as `#image` or `#last` |
| `name_only` | A change of name only, including names written as plain text |

Naming the change narrows the list: a new image for `hero#image` does not list places that only read the description. The analysis changes nothing and starts no generation.

### Continuity Check

A continuity check compares the ledger with every scene in your `script` documents. Scenes are recognized by a numbered heading such as `## 1-3 Night, platform`, or by a heading `{#anchor}` when the script has no numbered headings.

| Result | Meaning |
| :--- | :--- |
| `confirmed_conflict` | Recorded events contradict each other, for example a character uses an item after losing it |
| `indeterminate` | Some scenes have no record, so a conflict can be neither confirmed nor ruled out. The uncovered scenes and any suspected conflicts are listed |
| `no_confirmed_conflict` | Every scene is recorded and no contradiction was found |

While scenes are missing from the ledger, only two different values at the same point of the same scene, without a `clear` event between them, count as a confirmed conflict; anything a missing scene could explain stays `indeterminate`. The check cites the events and sources it used and never changes your scripts, storyboards, or the ledger.

## The `@` Reference Picker and Inline Pills

Type `@` to open `Insert reference` at the caret.

![Document @ Reference Picker](../assets/screenshots/en/document-reference-picker.png)

### Picker Navigation

The keyboard hint bar changes with the highlighted row and shows keycaps for each available shortcut; at the root it shows `↑↓` preview, `/` or `→` expand, `#` selector, `Enter` insert, and `Esc` close. Each hint is its own item, so narrow popovers wrap between shortcuts without leaving stray separators. The picker header shows the count of currently loaded results only (`N results`, with `1 result` for one); the preview area below the list shows the selected reference's name, category tag, canonical address, and description when available.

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

Click `Insert asset…` in the document toolbar — or in the `More actions` menu when the compact toolbar has no room for it — to open the asset picker and insert a project image, video, or audio asset at the cursor as a canonical media reference such as `@{media:imports/ref.png}`. Filter the list by name or path, select an asset, and click `Insert`. Inserting is available in `Rich text` and `Source`; in `Preview` the action is disabled with a tooltip.

## Saving and Disk Conflict Resolution

The tab shows the filename. `Save` is shown inline when the document is loaded, has unsaved edits and has no disk conflict, or inside `More actions` when the compact toolbar does not fit it. During a disk conflict, `Save copy…` and `Overwrite…` stay available inline or in `More actions`; `Overwrite…` always opens the overwrite confirmation first.

If the AI Assistant or an external tool modifies the file on disk while you have unsaved edits in the editor, Openflow displays a conflict banner (`This file changed on disk. Saving is paused until you reload or overwrite it.`) with three safe recovery actions:

- **`Reload`**: Discards your unsaved editor changes and loads the latest disk version.
- **`Save copy…`**: Saves your current editor buffer to a new file so neither version is lost.
- **`Overwrite…`**: Confirms replacing the file on disk with your editor buffer.

## Outline Tab

Open the `Outline` tab in the Workspace left panel to view a live hierarchical list of all `H1`–`H6` headings in the active document. Click any heading to jump straight to that section. If a document has no headings, the panel displays `No headings in this document`.

## Workspace Search and Replace

Click the magnifying glass in the title bar and enter literal text. Optionally select `Match case`, then press `Enter` or click `Search`. Changing the query or case setting clears the previous results. Search again to continue.

Review the matches grouped by file. Enter the replacement text or leave it empty to delete the matches. Uncheck files you want to skip, then verify the match and file counts on the replace button before clicking it. Files that exceed the match display limit are excluded.

## Documents in Generation Prompts

Image, video, and audio generation prompts are written from the script by the author or AI and never reference script or storyboard documents or document sections; write the needed dialogue, action, and setting content directly into the prompt. Document references belong in text generation nodes only: a text generation node prompt can use `@{ep01-script}` for a whole document or `@{ep01-script/s01}` for an anchored section, and the referenced body is expanded into the text prompt.

- Headings are addressable only when they end with an explicit `{#anchor}`; keep referenced anchors stable.
- Dragging a document or section from the `Library` onto empty canvas opens `New text node with this` and creates a text generation node with the prompt reference `@{<address>}`. Clicking the document in the `Library` or a reference chip's `Jump to definition` opens the document in the Inspector. Document roots and sections do not appear as reference-rail cards.

---

[← Previous: Canvas and Generation](04-canvas-and-generation.md) | [Index](README.md) | [Next: AI Assistant, Skills, and Templates →](06-ai-assistant-skills-and-templates.md)
