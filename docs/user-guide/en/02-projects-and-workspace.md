# Projects and Workspace

This chapter covers managing projects in the `Projects` directory, the V2 project folder layout, migrating legacy projects, navigating the Workspace shell, and protecting your work with Undo/Redo, `Version history`, and `Trash`.

## Projects Directory

Open `Projects` from the Global Sidebar to manage every local project registered in Openflow.

> **[Screenshot Placeholder: `projects-directory`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/projects-directory.png`
> - **Capture method:** `cargo run -p ui --example ui_snapshot -- --routes projects --locale en --modes light --size 1280x800`
> - **What to show:** The Projects directory screen in light mode at 1280×800 showing the search bar, All / Current project filter, Last opened / Name sort controls, Grid/List view toggle, and project cards with canvas counts and More actions menus.
> - **Replace this block with:** `![Openflow Projects Directory](../assets/screenshots/en/projects-directory.png)`

### Searching, Filtering, Sorting, and Views

| Control | Options |
| :--- | :--- |
| Search (`Search projects`) | Filters visible projects by name or path; shows `visible / total` count and a `Clear filters` action when active. |
| Filter | `All` or `Current project`. |
| Sort | `Last opened` (most recent first) or `Name` (alphabetical). |
| Layout | `Grid view` (project cards with canvas counts and status badges) or `List view` (table with `Project`, `Canvas`, `Status`, and `Last opened` columns). |

### Project Actions

Top-bar and per-project `More actions` menus provide the full project lifecycle:

| Action | Shortcut / Location | Behavior |
| :--- | :--- | :--- |
| `New project…` | `Cmd/Ctrl+N` | Opens the `New project` dialog to initialize a new V2 project folder. |
| `Open project…` | `Cmd/Ctrl+O` | Opens an existing project folder on disk. |
| `Rename…` | Card / row menu | Updates the project display name (`Rename project`). |
| `Export archive…` | Card / row menu | Exports the project folder as a portable ZIP archive via a background task. |
| `Show in Finder` / `Show in File Explorer` / `Show in file manager` | Card / row menu | Opens the project directory in your operating system's file manager. |
| `Relocate…` | Card / row menu or `Folder not found` prompt | Rebinds a moved project folder on disk without losing registration history. |
| `Remove from recent…` | Card / row menu | Removes the project from Openflow's recent list while keeping the folder and all files intact on disk. Close the project first if it is currently open. |

If you open a folder whose project ID already matches another registered location (`This project already exists elsewhere`), Openflow lets you either **Open as copy** (assigning a distinct copy) or **Relocate original** (updating the existing registration to the new folder).

### Creating a New Project

Click `New project…` (`Cmd/Ctrl+N`) to configure:

- **Project name** (required) and **Description (optional)**.
- **Project folder** (`Choose folder…`): Must be a writable directory. If the chosen folder already contains files and you entered an initial prompt, Openflow warns you and offers `Remove prompt and open` to open it as an existing project.
- **Initial instruction (optional)**: Optional opening brief sent to the AI Assistant immediately after creation.
- **Creative defaults**:
  - `Aspect ratio`: Two positive integers separated by a colon (for example, `16:9` or `9:16`).
  - `Resolution`: Short-side pixel tier (for example, `1080p`).
  - `Frame rate`: Positive integer (for example, `24`).
  - `Content language`: BCP 47 language tag (for example, `en` or `zh-CN`) used for names and prompts.
- **Default models (optional)**: Optional provider and model pairs for `text`, `image`, `video`, and `audio` tasks.

> **[Screenshot Placeholder: `new-project-dialog`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/new-project-dialog.png`
> - **Capture method:** `cargo run -p ui --example ui_snapshot -- --overlays new-project --locale en --modes light --size 1280x800`
> - **What to show:** The New project modal dialog displaying Project name, Description, Choose folder picker, Creative defaults (Aspect ratio, Resolution, Frame rate, Content language), and Default models fields.
> - **Replace this block with:** `![New Project Dialog](../assets/screenshots/en/new-project-dialog.png)`

## V2 Project Folder Anatomy

Every Openflow V2 project is a self-contained directory on disk:

```text
my-project/
├── openflow.toml     # Project manifest: identity, display name, creative defaults, default models
├── entities/         # Reusable semantic entities (*.xml): characters, locations, props, styles, voices, other
├── nodes/            # Generation node recipes (*.xml): text, image, video, and audio nodes
├── docs/             # Markdown documents (*.md): scripts, storyboards, lore, notes
├── canvases/         # Pure-view canvas layouts (*.json): node positions, groups, notes, viewport state
└── media/
    ├── imports/      # User-imported reference images, audio, and video assets
    └── outputs/      # Adopted and candidate media generated by nodes
```

Because every semantic object lives in plain text files and `canvases/*.json` stores only layout and view projections, you can inspect, back up, or version-control your project with standard Git tools at any time.

## Migrating Legacy V1 Projects

When you open a folder created with the legacy V1 format, Openflow detects it and displays the **Legacy project** dialog instead of modifying it in place.

> **[Screenshot Placeholder: `legacy-migration-dialog`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/legacy-migration-dialog.png`
> - **Capture method:** `cargo run -p ui --example ui_snapshot -- --overlays legacy-migration --locale en --modes light --size 1280x800`
> - **What to show:** The Legacy project migration dialog explaining the legacy canvas count, read-only preservation of the source folder, and the Migrate with AI button.
> - **Replace this block with:** `![Legacy Project Migration Dialog](../assets/screenshots/en/legacy-migration-dialog.png)`

The supervised migration workflow keeps your original project untouched:

1. Click `Migrate with AI` and choose an empty target folder for the new V2 project.
2. Openflow initializes the new V2 workspace and mounts the original folder **read-only** at `legacy/`.
3. The AI Assistant launches a supervised migration session guided by the built-in `project-migration` skill (`Project migration guide`), mapping legacy canvases, entities, prompts, and media into the new V2 structure and recording `Adopted outputs`.
4. Review the **Migration result** dialog:
   - If blocking diagnostics or unresolved media references remain, click `Keep editing` to resolve them with the Assistant or in the Inspector.
   - Once there are zero blocking diagnostics and every media reference resolves, click `Finish migration` to create an initial checkpoint and detach the legacy mount.

## Workspace Shell Layout

Opening a project loads the **Workspace**, organized into five coordinated regions:

> **[Screenshot Placeholder: `workspace-overview`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/workspace-overview.png`
> - **Capture method:** `cargo run -p ui --example ui_snapshot -- --routes workspace --locale en --modes light --size 1280x800`
> - **What to show:** The main Workspace view in light mode at 1280×800 showing the Titlebar (History, Share, Run, Canvas/Document/Split mode switcher), Tab bar, Left Panel tabs, central Canvas/Document area, Right Panel (Inspector / Assistant), and Status bar.
> - **Replace this block with:** `![Openflow Workspace Overview](../assets/screenshots/en/workspace-overview.png)`

### Titlebar and Center Modes

The Workspace titlebar provides quick project controls:

- **`History`**: Opens the `Version history` drawer (`Cmd/Ctrl+Shift+H`).
- **`Share`**: Triggers project export/sharing options.
- **`Run` / `Stop`**: Starts or halts active generation runs.
- **Center Mode Switcher**: Switches the central stage between three modes:
  - `Canvas`: Full-width infinite semantic canvas.
  - `Document`: Full-width rich-text / Markdown document editor.
  - `Split`: Side-by-side canvas and document editors for simultaneous writing and visual assembly.

### Tab Bar

The tab bar above the center stage tracks open canvases and documents alongside quick navigation back to `Projects` and `Workspace`. Right-click any tab for `Close` (`Cmd/Ctrl+W`), `Close others`, `Close all`, and `Reopen closed tab` (`Cmd/Ctrl+Shift+T`).

### Left Panel (6 Tabs)

Toggle the left panel with `Cmd/Ctrl+B` (when focus is outside the Rich Text Editor). It houses six tabs:

| Tab | Role |
| :--- | :--- |
| `Files` | Hierarchical project file tree with `New file…`, `New folder…`, `Rename…` (`F2`), `Delete` (`Cmd/Ctrl+Backspace`), `Refresh`, `Reveal in Finder`, and `Filter files and nodes`. |
| `Outline` | Live heading tree for the active document. |
| `Assets` | Project-scoped media assets and imports. |
| `Skills` | Built-in and custom AI skills available to the Assistant. |
| `Templates` | `Drafting` and `Fragment` templates across `Built-in`, `Global`, and `Project` scopes with side preview. |
| `Library` | Semantic index of all project entities, generation nodes, and documents. |

### Right Panel (2 Tabs)

Toggle the right panel with `Cmd/Ctrl+J`. It switches between:

- **`Inspector`**: Context-sensitive editor for the selected entity, generation node recipe, document reference, or broken links.
- **`Assistant`**: The embedded AI Assistant conversation panel with `@` mentions, `/` skills, Plan Mode, and approval cards.

### Status Bar

The bottom status bar displays live workspace state:

- Save indicator (`Saved`, `Unsaved`, or `Saving…`).
- Active view metadata (`N nodes · M edges` on a canvas, or `Markdown` / `Text` in a document).
- Capability alerts (`N capabilities unavailable`) when optional dependencies or providers need attention.
- `Tasks` button to open the `Background tasks` center.

## Project-Wide Undo and Redo

Openflow maintains unified Undo (`Cmd/Ctrl+Z`) and Redo (`Cmd/Ctrl+Shift+Z`, or `Ctrl+Y` on Windows/Linux) across canvas mutations, Inspector edits, single-file restores, candidate take adoptions, and object deletions.

## Version History (`Cmd/Ctrl+Shift+H`)

Every V2 project uses local Git checkpoints so you can safely experiment, compare changes, and roll back at any time. Open the `Version history` drawer from the titlebar `History` button or by pressing `Cmd/Ctrl+Shift+H`.

> **[Screenshot Placeholder: `workspace-version-history`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/workspace-version-history.png`
> - **Capture method:** `cargo run -p ui --example ui_snapshot -- --overlays workspace-version-history --locale en --modes light --size 1280x800`
> - **What to show:** The Version history drawer open on the right side of the Workspace showing the manual Checkpoint title input, Create checkpoint button, list of manual and automatic checkpoints with HEAD badge, and Preview changes diff pane with Restore project and per-file Restore actions.
> - **Replace this block with:** `![Workspace Version History Drawer](../assets/screenshots/en/workspace-version-history.png)`

### Manual and Automatic Checkpoints

- **Manual checkpoints**: Enter a `Checkpoint title` (for example, `Locked Episode 1 storyboard`) and click `Create checkpoint`. If no files changed since the last checkpoint, Openflow reports `No changes to checkpoint.`.
- **Automatic checkpoints**: Openflow records automatic checkpoints at key boundaries and groups consecutive automatic entries (`N automatic checkpoints`):
  - `Project created`
  - `Before assistant edit`
  - `Before cascade run`
  - `After idle`
  - `On project close`

### Diff Preview and Restore

Select any checkpoint to open `Preview changes`, which summarizes `Added`, `Modified`, and `Deleted` files along with inline text diffs (binary files show `Binary file changed.`). Before restoring, Openflow also reports media impact:

- Media files that will be restored automatically from `Trash`.
- Missing media files or media conflicts with the working tree (resolve listed media conflicts before restoring).

You can restore at two granularities:

- **Single-file restore**: Click `Restore` next to an individual file in the diff list (`Only this file changes. You can undo the restore.`).
- **Full project restore**: Click `Restore project` to roll back the entire project to that checkpoint, or `Create restore checkpoint` to record the restoration cleanly in history.

## Trash (`Cmd/Ctrl+Shift+R`)

Replaced, superseded, or removed media files are not deleted immediately—Openflow moves them to `Trash` for **7 days** so you can recover earlier takes or reference images. Open the `Trash` drawer with `Cmd/Ctrl+Shift+R`.

> **[Screenshot Placeholder: `workspace-trash`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/workspace-trash.png`
> - **Capture method:** `cargo run -p ui --example ui_snapshot -- --overlays workspace-trash --locale en --modes light --size 1280x800`
> - **What to show:** The Trash drawer showing item count and total size summary, trashed media rows with reason badges, file sizes, days remaining, Restore buttons, and the Empty trash action.
> - **Replace this block with:** `![Workspace Trash Drawer](../assets/screenshots/en/workspace-trash.png)`

Each trashed item displays its reason (`Replaced`, `Variant removed`, `Source deleted`, `Superseded result`, `Candidate not adopted`, or `Moved to trash`), file size, and remaining retention (`N days left`, `Less than a day left`, or `Expired`).

- **Restore**: Click `Restore` on any row to return the file to its original project path.
- **Active-input protection**: When you click `Empty trash`, Openflow permanently deletes unreferenced items to free disk space and warns if any candidate takes will break. Any file still referenced as an active input by an entity, node, or document is automatically protected and kept (`N items were kept because they are still referenced.`).

---

[← Previous: Getting Started](01-getting-started.md) | [Index](README.md) | [Next: Semantic Library and Entities →](03-semantic-library-and-entities.md)
