# Projects and Workspace

This chapter covers managing projects in the `Projects` directory, the V3 project folder layout, migrating legacy projects, navigating the Workspace shell, and protecting your work with Undo/Redo, `Version history`, and `Trash`.

## Projects Directory

Open `Projects` from the Global Sidebar to manage every local project registered in Openflow.

![Openflow Projects Directory](../assets/screenshots/en/projects-directory.png)

Use the single filter bar to narrow the results. The badge beside `Projects` shows the total. When filtering, it shows matches followed by the total. Cards wrap in equal columns and show the cover, project name, and any available canvas count and last-opened time; missing fields are omitted. The `…` menu stays visible on the current project. Hover over another card to reveal its menu.

### Searching, Filtering, Sorting, and Views

| Control | Options |
| :--- | :--- |
| Search (`Search projects`) | Filters visible projects by name or path; shows `visible / total` count and a `Clear filters` action when active. |
| Filter | `All` or `Current project`. |
| Sort | `Last opened` (most recent first) or `Name` (alphabetical). |
| Layout | `Grid view` (project cards with canvas counts and status badges) or `List view` (table with `Project`, `Canvas`, `Status`, and `Last opened` columns). |

### Project Actions

Use the page header to open or create projects and `More actions` beside a card title to manage that project.

| Action | Shortcut / Location | Behavior |
| :--- | :--- | :--- |
| `New project…` | `Cmd/Ctrl+N` | Opens the `New project` dialog to initialize a new V3 project folder. |
| `Open project…` | `Cmd/Ctrl+O` | Opens an existing project folder on disk. |
| `Rename…` | Card / row menu | Updates the project display name (`Rename project`). |
| `Export archive…` | Card / row menu | Exports the project folder as a portable ZIP archive via a background task. |
| `Show in Finder` / `Show in File Explorer` / `Show in file manager` | Card / row menu | Opens the project directory in your operating system's file manager. |
| `Relocate…` | Card / row menu or `Folder not found` prompt | Rebinds a moved project folder on disk without losing registration history. |
| `Remove project…` | Card / row menu | Opens the `Remove “<name>”?` confirmation. It explains that the project is removed from Openflow and that its folder stays on disk unless you also move it to the system Trash (`Recycle Bin` on Windows). The folder path appears in a single-line monospace row with a copy button; hover the path to see it in full. Leave `Also move the project folder to the Trash` unchecked to remove only the project from Openflow and keep the folder and all files on disk; check it to also move the folder to the system Trash (`Recycle Bin` on Windows), where you can restore it. Close the project first if it is currently open (`Close this project before removing it.`). |

![Rename Project Dialog](../assets/screenshots/en/projects-rename.png)

![Remove Project Confirmation Dialog](../assets/screenshots/en/projects-delete.png)

If you open a folder whose project ID already matches another registered location (`This project already exists elsewhere`), Openflow lets you either **Open as copy** (assigning a distinct copy) or **Relocate original** (updating the existing registration to the new folder).

### Creating a New Project

Click `New project…` (`Cmd/Ctrl+N`) to configure:

- **Project name** (required) and **Description (optional)**.
- **Project folder** (`Choose folder…`): Must be a writable directory. If the chosen folder already contains files and you entered an initial prompt, Openflow warns `This folder already contains files. Choose an empty folder to create a project, or open it without the initial instruction.` and offers `Open without prompt` to open it as an existing project without sending that initial instruction.
- **Creative defaults**:
  - `Aspect ratio`: Choose `16:9`, `9:16`, or `1:1`.
  - `Resolution`: Choose `720p`, `1080p`, or `2160p`.
  - `Frame rate`: Choose `24 fps`, `30 fps`, or `60 fps`.
  - `Content language`: Choose `简体中文`, `English`, `日本語`, `한국어`, or `Custom…`; `Custom…` reveals a field for a BCP 47 language tag (for example, `en` or `zh-CN`) used for names and prompts. Text generation nodes are told to write in this language; nothing is added to image, video, or audio prompts.
- **Default models (optional)**: Expand this collapsed section to set one dropdown each for `Text`, `Image`, `Video`, and `Audio` tasks. Each lists the configured models that can perform that task as `provider · model`; leave a task at `Not set` to keep its default unassigned. A task with no configured models stays disabled with a hint to add models in `Settings`.
- **Initial instruction (optional)**: Optional opening brief sent to the AI Assistant immediately after creation. It is not sent when you choose `Open without prompt` for a non-empty existing folder.

When the new-project form is taller than the window, a draggable native scrollbar appears so you can scroll to Creative defaults, Default models, and Initial instruction.

![New Project Dialog](../assets/screenshots/en/new-project-dialog.png)

## V3 Project Folder Anatomy

Every Openflow V3 project is a self-contained directory on disk:

```text
my-project/
├── openflow.toml     # Project manifest: schema_version = 3, identity, display name, creative defaults, default models
├── entities/         # Reusable semantic entities (*.xml): characters, locations, props, styles, voices, other
├── docs/             # Markdown documents (*.md): scripts, storyboards, lore, notes
├── canvases/         # Per-canvas folders for layout, generation nodes, and results
│   ├── main/
│   │   ├── canvas.json   # Pure-view canvas layout: node positions, notes, viewport state
│   │   ├── nodes/        # Generation node recipes (*.xml): text, image, video, and audio nodes
│   │   └── results/      # Adopted outputs for nodes in this canvas
│   └── <canvas>/...      # Additional canvases follow the same layout
├── .agents/          # Project skills (skills/) and templates (templates/), saved in version history
└── media/
    ├── imports/      # User-imported reference images, audio, and video assets
    └── outputs/      # Adopted and candidate media generated by nodes
```

Because every semantic object lives in plain text files and each `canvases/<canvas>/canvas.json` stores only layout and view projections, you can inspect, back up, or version-control your project with standard Git tools at any time.

## Migrating Legacy V1 Projects

When you open a folder created with the legacy V1 format, Openflow detects it and displays the **Legacy project** dialog with the affected folder name instead of modifying it in place.

![Legacy Project Migration Dialog](../assets/screenshots/en/legacy-migration-dialog.png)

The supervised migration workflow keeps your original project untouched:

1. Click `Migrate with AI…` and choose an empty target folder for the new V3 project.
2. Openflow initializes the new V3 workspace and mounts the original folder **read-only** at `legacy/`.
3. The new project opens with the migration session focused in the **Assistant** panel, showing the live checklist, tool calls, and transcript while it works. The AI Assistant follows the built-in `project-migration` skill (`Project migration guide`), mapping legacy canvases, entities, prompts, and media into the new V3 structure and recording `Adopted outputs`.
4. Review the **Migration result** dialog:
   - The dialog always shows a structured localized summary: a status row, the new project's name and path, and the `Adopted outputs` list with node names and monospace source paths. The raw Assistant report stays collapsed under `View migration report (original)`.
   - If blocking diagnostics or unresolved media references remain, click `Keep editing` to resolve them with the Assistant or in the Inspector.
   - Once there are zero blocking diagnostics and every media reference resolves, click `Finish migration` to create an initial checkpoint and detach the legacy mount.

![Legacy Project Migration Result Dialog](../assets/screenshots/en/legacy-migration-result.png)

An unfinished migration stays tied to its project: after closing the result dialog or restarting Openflow, reopening the project focuses that same migration session with its saved transcript, so you can continue where it stopped. Once the migration is finished, reopening the project starts a new Assistant session instead.

## Workspace Shell Layout

Opening a project loads the **Workspace**, organized into five coordinated regions:

![Openflow Workspace Overview](../assets/screenshots/en/workspace-overview.png)

### Header, Tabs, and Center Modes

The workspace header is one rail containing the project switcher, open tabs, save badge, view switch, and toolbar actions. The borderless badge shows the save state, and the segmented control switches views. At narrow widths or enlarged text the project name truncates so the active tab and its close button, `All tabs` menu, explicit Run scope, save state, and right-side actions remain reachable.

- **Home button**: the home icon at the far left of the header returns to `Home`.
- **Project switcher**: the current project name to the right of the left-sidebar toggle opens a menu listing recent projects (the active project is checked), `New project…`, and `All projects`. Selecting another project opens it in the Workspace; selecting `All projects` opens the `Projects` directory.
- **Sidebar toggles**: the panel buttons near the left edge and at the far right of the header collapse and expand the left and right sidebars. In `Canvas` mode at desktop window widths, the left and right side panels float over the full-width canvas, each with a drag handle on its inner edge; opening, closing or resizing either panel only shows, hides or resizes the overlay, so the canvas content stays exactly where it is on screen. In `Document` and `Split` modes, and in the compact layout, the panels sit beside the center, which animates smoothly to reclaim their width.
- **Tabs**: Each canvas or document you open — from the file tree, search results, templates, skills, or reference jumps — opens in its own tab inline in the header, and clicking an already-open file switches to its existing tab instead of creating a duplicate. A canvas tab shows the canvas name, such as `main`, and a document tab shows its file name; hover the name to see the full path and whether it has unsaved changes. The close button shows on the active tab and on any tab you point at. A dot in its place means the document has unsaved changes. The active tab stays directly visible with its full close button; a long label elides before the close button, and whole tabs that do not fit move into the `All tabs` menu at the end of the tab area. Right-click a tab to see which tab the close command targets. Drag a tab to change its position, or choose `Move left` or `Move right` from its right-click menu; the active tab stays active. `Close others` is available when more than one tab is open. You can also close all tabs or reopen the last closed tab with `Cmd/Ctrl+Shift+T`.
- Open `More` for `Version history`, `Trash`, or `Assemble film`.
- **`Share`**: Triggers project export/sharing options. In the compact layout, `Share` moves into the `More` menu.
- **`Run` / `Stop`**: The Run action names its generation scope in the visible action text and tooltip in every layout. When at least one generation node is selected, it reads `Run selected` and plans those selected generation nodes plus their required upstream generation nodes; selecting other card types does not change the scope. When no generation node is selected, it reads `Run all` and plans every generation node on the current canvas. A canvas with no generation nodes keeps the generic `Run` label and its tooltip states that there are none. The Run button reserves room for the widest scope label so surrounding actions stay in place when the selection changes. `Run` is available in `Canvas` mode on an open canvas; while Workspace search is open or another center mode is active, its tooltip explains why it is unavailable. During an active run the button becomes `Stop` and halts that run.
- **Center modes**
  - `Canvas`: Full-width infinite semantic canvas. At desktop window widths the side panels float over it instead of shrinking it.
  - `Document`: Full-width rich-text / Markdown document editor.
  - `Split`: Side-by-side canvas and document editors for simultaneous writing and visual assembly. Each pane header shows the name of its open canvas or document. Drag the divider to resize the panes. Double-click it to restore equal widths.

![Workspace Split View](../assets/screenshots/en/workspace-split-view.png)

![Workspace Tab Context Menu](../assets/screenshots/en/workspace-tab-context-menu.png)

### Workspace Search and Replace

Click the magnifying-glass search icon in the header to open the **Workspace full-text search** panel across every script, entity XML, generation node, and text file in the project. Opening the panel moves focus to the query field:

- Enter a query, optionally select `Match case`, then press `Enter` or click `Search`. Changing either setting clears the results.
- Enter replacement text in `Replace with` and check the target files. Verify the file and match counts on the replace button before confirming.
- Click the close button beside the panel title, click the header search icon again, or press `Esc` to close the search panel. Explicit dismissal returns focus to the previous control, or to a fallback when that control is no longer usable, unless a different destination already owns focus. `Esc` leaves active IME composition untouched in either the query or replacement field; otherwise it clears a non-empty query and its results and returns focus to the query, and closes the panel only when the query is empty. Opening a file from the file tree or search results, or switching between `Canvas`, `Document`, and `Split`, also closes it. While search is open, the status bar hides canvas statistics and the Run action is unavailable.
- Long file paths and match snippets elide, with tooltips showing the full path or matching line; the results list has a hover scrollbar that returns to the top when a new report arrives, and matched text stays emphasized.

![Workspace Full-Text Search and Replace](../assets/screenshots/en/workspace-search.png)

### Left Panel (6 Tabs)

Toggle the left panel with `Cmd/Ctrl+B` (when focus is outside the Rich Text Editor) or with the `Collapse left sidebar` / `Expand left sidebar` button near the left edge of the header. In `Canvas` mode at desktop window widths the panel floats over the canvas and dragging its inner handle resizes it without moving the canvas; in other center modes and the compact layout it slides and fades to give the document the full width. It houses six tabs:

| Tab | Role |
| :--- | :--- |
| `Files` | Hierarchical project file tree with `New file…`, `New folder…`, `Rename…` (`F2`), `Delete…` (`Cmd/Ctrl+Backspace`), `Refresh`, `Reveal in Finder`, and `Filter files and nodes`. The filter field takes its own row, with new file, new folder, refresh, and show hidden files buttons beneath it. `Refresh` keeps the current tree visible while it reloads in the background and shows a spinner until the reload finishes; changes made outside Openflow refresh only the affected folders without showing the spinner; an empty tree states whether the project has no files or the filter matches nothing, and a no-match filter offers `Clear filter`. |
| `Outline` | Live heading tree for the active document. |
| `Assets` | Embedded project-scoped asset browser with search, folder and type filters, import, selection details, drag-and-drop import, and `Open Asset Library` for the top-level `Assets` page. |
| `Skills` | Built-in and custom AI skills available to the Assistant. |
| `Templates` | `Drafting` and `Fragment` templates across `Built-in`, `Global`, and `Project` scopes with side preview. |
| `Library` | Semantic index of the project's global entities and documents. |

Right-click a file or folder to select it and open its menu. Press `F2` to rename it. Save becomes available when you enter a valid, different name.

To delete several files or folders at once, select them first: `Cmd/Ctrl`+click adds or removes one item, `Shift`+click or `Shift+↑`/`Shift+↓` selects a range, and `Cmd/Ctrl+A` selects every item currently shown. The row under the filter field then shows how many items are selected, with `Deselect` and a delete button; you can also press `Cmd/Ctrl+Backspace` or right-click the selection. The confirmation lists the exact paths, and a folder counts as one item together with everything inside it. If some items cannot be deleted, a notification offers `View failures`. Press `Esc` to return to a single selection.

**Check the project-relative path before deleting.** Deletion from the file tree permanently removes the file or the entire folder and its contents from disk. You cannot restore these items from project Trash.

![Workspace File Tree Context Menu](../assets/screenshots/en/workspace-file-tree-context-menu.png)

![Workspace File Rename Dialog](../assets/screenshots/en/workspace-file-rename.png)

![Workspace File Delete Confirmation Dialog](../assets/screenshots/en/workspace-file-delete-confirm.png)

Switching to the `Assets` tab shows the active project's asset browser directly in the left panel: search assets, switch folders or media types, import with the picker or drag and drop, select items for details, or click `Open Asset Library` to open the full `Assets` page. Assets load when the tab is first opened and refresh each time the tab becomes active. Clicking a card selects it (double-click a media card to preview it, or a folder to enter it); choose `Select assets` to toggle cards in multi-select mode instead. Once a selection is active, the row shows the selected count (`N selected`) with `Deselect` and the `Show details` button for `Preview…`, `Add to canvas`, `Reveal in Finder` (system file manager on other platforms), and `Delete`. Available actions depend on the asset type and whether a canvas is open.

![Workspace Left Sidebar Assets Tab](../assets/screenshots/en/workspace-left-assets.png)

### Right Panel (2 Tabs)

Toggle the right panel with `Cmd/Ctrl+J` or with the `Collapse right sidebar` / `Expand right sidebar` button at the far right of the header. In `Canvas` mode at desktop window widths it floats over the right edge of the canvas with a drag handle on its inner edge; toggling or resizing it never moves the canvas content. In other center modes and the compact layout it slides and fades in or out, and switches between:

- **`Inspector`**: Context-sensitive editor for the selected entity, generation node recipe, document reference, or broken links. Its sticky header starts with `Back` and `Forward` history buttons (`Cmd/Ctrl+[` and `Cmd/Ctrl+]`), then keeps `Name`, `Locate on Canvas`, and `Send to Assistant` visible, while identity and advanced controls collapse below the primary content. Generation nodes also show a `For: <entity>` link when their source can be identified.
- **`Assistant`**: The embedded AI Assistant conversation panel with `@` mentions, `/` skills, Plan Mode, and approval cards.

### Status Bar

The bottom status bar displays live workspace state:

- Active view metadata (`N nodes · M edges` on a canvas, or `Markdown` / `Text` in a document).
- Capability alerts (`N capabilities unavailable`) when optional dependencies or providers need attention.
- `Tasks` button to open the `Background tasks` center.
- Trash button with a count badge (hidden when the trash is empty and capped at `99+`) to toggle the `Trash` panel. Its tooltip shows the shortcut: `Trash (⌘⇧R)` on macOS or `Trash (Ctrl+Shift+R)` elsewhere.

## Project-Wide Undo and Redo

Openflow maintains unified Undo (`Cmd/Ctrl+Z`) and Redo (`Cmd/Ctrl+Shift+Z`, or `Ctrl+Y` on Windows/Linux) across canvas mutations, Inspector edits, single-file restores, candidate take adoptions, and object deletions.

## Version History (`Cmd/Ctrl+Shift+H`)

Choose `More` → `Version history` or press `Cmd/Ctrl+Shift+H` to review local Git checkpoints.

![Workspace Version History Drawer](../assets/screenshots/en/workspace-version-history.png)

The `HEAD` badge marks the current checkpoint. Selecting a checkpoint shows `Checkpoint: <title> · <short ID>` and the safety caption `Compared with the current project. Nothing changes until you confirm a restore.` above the change summary; hover a timestamp for `Saved <time>`. Read any warnings above `Affected files` before restoring.

### Manual and Automatic Checkpoints

- **Manual checkpoints**: Enter a `Checkpoint title` (for example, `Locked Episode 1 storyboard`) and click `Create checkpoint`. If no files changed since the last checkpoint, Openflow reports `No changes to checkpoint.` While it is being created, the title field and button are disabled and the button tooltip reads `Creating checkpoint…`.
- **Automatic checkpoints**: Openflow records automatic checkpoints at key boundaries and groups consecutive automatic entries (`N automatic checkpoints`):
  - `Project created`
  - `Before assistant edit`
  - `Before cascade run`
  - `After idle`
  - `On project close`

### Diff Preview and Restore

Select any checkpoint to open `Preview changes`, which summarizes `Added`, `Modified`, and `Deleted` counts and lists each affected file with its path (middle-elided with a full-path tooltip) and change status. Select a file to view `Changes in <path>` as a numbered, wrapped diff; binary files show `Binary file changed.` Before restoring, Openflow also reports media impact:

- Media files that will be restored automatically from `Trash`.
- Missing media files or media conflicts with the working tree (resolve listed media conflicts before restoring).

You can restore at two granularities:

- **Single-file restore**: Choose `Restore…` next to a file, check the path in the dialog, then click `Restore`. Only that file changes. You can undo the restore.
- **Full project restore**. Review the changes and diff, then choose `Restore project…`. `Restore project…` stays disabled when there are no file changes and no media files to restore from Trash (tooltip `No changes relative to this checkpoint.`), and while media conflicts remain (`Resolve the listed media conflicts before restoring.`). Check the checkpoint ID and the numbers of files to add, overwrite, and delete. Click `Restore project` to apply the changes or cancel to leave the project unchanged. After a restore succeeds, a success alert shows `Project restored to <short ID>.` once with a `Create restore checkpoint` action to record the restoration; that button is disabled with a `Creating restore checkpoint…` tooltip while the checkpoint is being created.

When the checkpoint list is empty, the panel shows `No checkpoints yet` and `Create a checkpoint above to save the current project state.` Loading shows `Loading checkpoints…`, and a failed history load shows an error alert with `Retry`.

## Trash (`Cmd/Ctrl+Shift+R`)

Discarded generation candidates, candidates whose generation node no longer exists, and replaced, removed or deleted media files are not deleted immediately—Openflow moves them to `Trash` for **7 days** so you can recover earlier takes or reference images. Items still waiting in a node's candidate strip are not listed in the trash; they keep their own countdown in the strip. Open the `Trash` panel from the status-bar trash button, from `More` → `Trash`, or with `Cmd/Ctrl+Shift+R`.

![Workspace Trash Drawer](../assets/screenshots/en/workspace-trash.png)

The panel header shows the item count and total size, for example `5 items · 12.3 MB`, followed by the reminder `Items stay recoverable for 7 days, then are deleted permanently.` The panel groups entries by removal date (`Today`, `Yesterday`, and `Earlier`) and lists them as rows. Each row starts with a compact square thumbnail for images or a video poster, or a type icon for audio, documents, and other files, followed by the title (candidate rows use the node display name and take number, for example `Rainy doorway · #2`, falling back to the file name when the node no longer exists), the project-relative path (long paths elide in the middle with a full-path tooltip), the `Removed <date/time>` timestamp, and a caption with `reason · size · cleanup`. The cleanup text reads `Cleans in N days`, uses the warning color on the final day (`Cleans in 1 day`), and reads `Cleans soon` when cleanup is imminent; hover the caption for `Deletes on <date/time>`. The reason is `Replaced`, `Variant removed`, `Source deleted`, `Superseded result`, `Candidate not adopted`, `Discarded`, or `Moved to trash`. Hovering, focusing, or selecting a row reveals a primary `Restore` button and a danger-outline `Delete permanently` button with their icons.

### Filtering and Selection

- **Filters**: Use the `All`, `Candidates`, `Media`, and `Other` segments at the top of the panel. Each segment shows its item count, and selecting one immediately narrows the list.
- **Select items**: Click a row to select only that item, `Cmd/Ctrl` + click to toggle one item, or `Shift` + click to select a contiguous range. The `Select all` checkbox selects every item in the current filter (it shows a mixed state when only some items are selected).
- **Keyboard**: Use `↑` and `↓` to move focus between rows, `Space` to open the media viewer for the focused image, video or audio item, `Enter` to restore the selection (or the focused row when nothing is selected), `Delete` or `Backspace` to ask for permanent deletion of the selection (or the focused row when nothing is selected), and `Cmd/Ctrl+A` to select all items in the current filter. Double-clicking a media row also opens the viewer.
- **Bulk actions**: When a selection exists, the toolbar replaces `Empty trash` with `Restore N` and `Delete permanently`, with `Delete permanently` as the rightmost action, and shows `N selected` and `Deselect` beside `Select all`. Filter changes remove items that are no longer visible from the selection.

### Restoring and Permanent Deletion

- **Restore**: Restore one item from its row or restore all selected items with `Restore N`. A restored discarded candidate returns to its node's candidate strip with a fresh 7-day retention period and shows a `Back in <node>'s candidates` toast with a `Show` action that centers the node on the canvas. If the candidate's generation node was deleted, it is restored to project assets under `media/outputs/` and shows `Node was deleted — restored to Assets (media/outputs/…)` with a `Show` action that reveals the restored file in Files. Other restored media returns to its original project path and its toast also offers `Show` to reveal the file in Files.
- **Restore feedback**: When several items are restored, Openflow shows one summary toast (`Restored N items`) and counts any failures; a failed restore shows a localized error message.
- **Permanent deletion and `Empty trash`**: Both ask for confirmation in a destructive dialog that names the item count and total size and states `This can’t be undone`. Cancel closes the dialog without changing anything. Once deleted, the files are removed from the trash and their candidate records are dropped from the task record.
- **Active-input protection**: Any file still referenced as an active input by an entity, node, or document is automatically protected and kept during `Empty trash`; the completion notice reports the freed space and how many items were kept (`N items were kept because they are still referenced.`).

### Panel States

While the first load runs, the header shows `Loading trash…` and the list shows skeleton rows. When the trash is empty it shows a `Trash is empty` state whose description reads `Discarded candidates and replaced or removed media stay here for 7 days so you can restore them.` If a filter has no matches, the panel shows `No items match this filter` with `Try another filter or show all items.` and a `Show all` action. When loading fails, it shows `Trash unavailable` with `Retry`. While an operation runs, the header shows `Working on trash items…`, and actions that are disabled explain the reason in a tooltip.

### Mid-panel restore from Inspector

If a bound media entry in the `Inspector` reports `The media file is missing.`, use its `Restore from trash` action to recover the file directly from the trash.

---

[← Previous: Getting Started](01-getting-started.md) | [Index](README.md) | [Next: Semantic Library and Entities →](03-semantic-library-and-entities.md)
