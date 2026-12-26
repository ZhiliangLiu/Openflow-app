# Shortcuts and Troubleshooting

This chapter provides a complete reference for Openflow's keyboard shortcuts, **Command Palette** and **Quick Open** navigation overlays, and step-by-step solutions for common configuration, media, sync, and startup issues.

---

## Keyboard Shortcuts Reference

In the tables below, `Cmd/Ctrl` means `Cmd` on macOS and `Ctrl` on Windows and Linux.

### Global

| Shortcut | Action |
| --- | --- |
| `Cmd/Ctrl+K` | Open **Command Palette…** (outside a canvas selection; inside a workspace with selected canvas nodes, opens the inline AI edit bar) |
| `Cmd/Ctrl+P` | Open **Quick Open…** (project file search) |
| `Cmd/Ctrl+,` | Open **Settings** |
| `Cmd/Ctrl+N` | **New project…** |
| `Cmd/Ctrl+O` | **Open Project…** |
| `Cmd/Ctrl+\` | **Toggle sidebar** |
| `F6` | **Focus next region** |
| `Shift+F6` | **Focus previous region** |
| `Cmd+M` | **Minimize** window (macOS) |
| `Cmd/Ctrl+Q` | **Quit Openflow** |

### Workspace

| Shortcut | Action |
| --- | --- |
| `Cmd/Ctrl+B` | **Toggle left panel** (disabled while editing inside Rich Text Editor so `Cmd/Ctrl+B` formats bold text) |
| `Cmd/Ctrl+J` | **Toggle right panel** |
| `Cmd/Ctrl+[` | **Back** in Inspector history (macOS: `Cmd+[`; other platforms: `Ctrl+[`; inactive in text editors and inputs) |
| `Cmd/Ctrl+]` | **Forward** in Inspector history (macOS: `Cmd+]`; other platforms: `Ctrl+]`; inactive in text editors and inputs) |
| `Cmd/Ctrl+Shift+S` | Toggle **Assemble film** panel |
| `Cmd/Ctrl+Shift+H` | Open **Version history** panel |
| `Cmd/Ctrl+Shift+R` | Open **Trash** panel |
| `Cmd/Ctrl+Shift+N` | Start a new conversation in the **Assistant** panel and focus the composer |
| `Cmd/Ctrl+W` | Close active workspace tab |
| `Cmd/Ctrl+Shift+T` | Reopen last closed workspace tab |
| `F2` | Rename the selected file tree entry, the selected canvas plain media card, or the highlighted conversation history row |
| `Cmd/Ctrl+Backspace` | Delete the selected file tree entries |
| `Shift+↑` / `Shift+↓` | Extend the file tree selection |
| `Cmd/Ctrl+A` | Select every item shown in the file tree |
| `Esc` | Dismiss active overlay, inline prompt, or workspace search |

### Semantic Library

| Shortcut | Action |
| --- | --- |
| `Cmd/Ctrl+Shift+A` | Add selected entity or asset to the active canvas |
| `Space` | Preview or toggle selection on the focused item |
| `Esc` | Cancel entity creation or clear active library overlay |

### Canvas

| Shortcut | Action |
| --- | --- |
| `Tab` | Open add-node menu on the semantic canvas |
| `Alt+Shift+F` | Arrange the whole canvas, or the current selection when two or more cards are selected (macOS: `Option+Shift+F`) |
| `Cmd/Ctrl+0` | **Fit view** |
| `Cmd/Ctrl+1` | **Reset zoom** |
| `Alt+Shift+G` | Turn **Snap to grid** on or off (macOS: `Option+Shift+G`) |
| `Delete` / `Backspace` | Delete selected canvas nodes |
| `Cmd/Ctrl+C` | Copy selected canvas nodes |
| `Cmd/Ctrl+V` | Paste canvas nodes |
| `Cmd/Ctrl+A` | Select all canvas nodes |
| `Cmd/Ctrl+Z` | **Undo** |
| `Cmd/Ctrl+Shift+Z` / `Ctrl+Y` | **Redo** |
| `Cmd/Ctrl+K` | Open inline AI edit prompt for selected unlocked canvas nodes |
| `Shift` + drag on empty canvas | Marquee-select multiple cards |
| `Space` + drag | Pan the canvas (you can also drag empty canvas space or use middle-mouse / trackpad pan) |

### Inspector Recipe

| Shortcut | Action |
| --- | --- |
| `Cmd/Ctrl+Enter` | Apply generation prompt and parameter edits |
| `↑` / `↓` | Navigate active `@` / `#` mention suggestions |
| `PageUp` / `PageDown` | Move by one visible page of mention suggestions |
| `Home` / `End` | Jump to the first or last mention suggestion |
| `Enter` / `Tab` | Accept selected mention suggestion |
| `/` or `→` | Drill into child members of the selected mention candidate |
| `#` | Open the selector list for the selected mention candidate |
| `←` | Step back one mention level when the current filter is empty |
| `Esc` | Restore a reopened closed chip or dismiss mention picker |

### Candidate Strip

| Shortcut | Action |
| --- | --- |
| `↑` / `←` | Select previous candidate take |
| `↓` / `→` | Select next candidate take |
| `Enter` | Adopt selected candidate take |
| `Space` | Preview the selected candidate take in the media viewer |
| `Delete` / `Backspace` | Move the selected non-adopted candidate take to trash (adopted takes cannot be discarded) |

### Trash Panel

| Shortcut | Action |
| --- | --- |
| `↑` / `↓` | Move focus between rows |
| `Space` | Open the media viewer for the focused image, video or audio item |
| `Enter` | Restore the selection, or the focused row when nothing is selected |
| `Delete` / `Backspace` | Ask for permanent deletion of the selection, or the focused row when nothing is selected |
| `Cmd/Ctrl+A` | Select all items in the current filter |
| `Cmd/Ctrl` + click | Toggle one item in the selection |
| `Shift` + click | Select a contiguous range |

### Media Viewer

| Shortcut | Action |
| --- | --- |
| `Esc` | Cancel drag, exit Compare mode, return from full screen to the dialog, or close viewer |
| `F` | Switch between the dialog and full screen |
| `←` / `→` | **Previous item** / **Next item** |
| `+` / `=` | Zoom in (full screen) |
| `-` | Zoom out (full screen) |
| `0` | Reset zoom to fit viewport (full screen) |
| `1` | Zoom to 100% native pixel size (full screen) |
| `I` | Toggle **File info** metadata drawer (full screen) |
| `C` | Toggle **Compare images** mode (full screen) |

### Video and Audio Players

| Shortcut | Action |
| --- | --- |
| `Space` | **Play** / **Pause** (when player is focused) |
| `Shift+←` / `Shift+→` | Seek backward / forward |
| `,` / `.` | Step backward / forward one frame (VideoPlayer only) |
| `M` | **Mute** / **Unmute** |
| `L` | Toggle **Loop** |

### Composer and Document Editor

| Shortcut | Action |
| --- | --- |
| `↑` / `↓` | Move through active mention suggestions |
| `PageUp` / `PageDown` | Move by one visible page of mention suggestions |
| `Home` / `End` | Jump to the first or last mention suggestion |
| `Enter` / `Tab` | Accept selected mention suggestion (Composer: `Enter` or `Tab`; Document: `Enter` or `Tab`) |
| `/` or `→` | Drill into child members of an active mention suggestion |
| `#` | Open the selector list for an active mention suggestion |
| `/` or `#` after a closed chip | Reopen a closed `@{...}` reference at that refinement |
| `←` | Step back one mention level when the current filter is empty |
| `Esc` | Restore a reopened closed chip or dismiss mention picker |
| `Cmd/Ctrl+B` | Toggle bold formatting (Document Rich Text Editor) |

---

## Command Palette and Quick Open

### Command Palette (`Cmd/Ctrl+K`)

Press `Cmd/Ctrl+K` to open the palette and type in `Search projects and commands…`. Results are grouped with shortcut keys on the right. Matching text in available result labels and file directory paths is emphasized while you type; long labels and directory paths elide (directories in the middle) and show the full label or relative path in a tooltip, and disabled commands keep their shortcut dimmed beside the reason. The footer groups the keys for moving (`↑↓`), opening or running (`↵`) and closing (`Esc`).

![Command Palette overlay with grouped actions and shortcut badges](../assets/screenshots/en/command-palette.png)

Type a prefix character at the start of the query to filter by scope:

| Prefix | Mode | Scope |
| --- | --- | --- |
| *(none)* | **All** | Searches **Recent**, **Projects**, **Files**, **Canvas nodes**, **Assets**, **Skills**, and **Commands**. |
| `@` | **Files** | Searches files inside the currently open project (scans up to 10,000 files; top 100 matches shown). |
| `#` | **Canvas nodes** | Searches nodes on the active canvas. |
| `>` | **Commands** | Searches application and workspace commands (such as **Open settings**, **Toggle sidebar**, **Go to {page}**, and **Open {section} settings**). |

Commands that require an active project (such as **Search project files**, opening the Library, creating an entity, or opening the Inspector) show `Open a project first` when no project is open.

### Quick Open (`Cmd/Ctrl+P`)

Press `Cmd+P` (macOS) or `Ctrl+P` (Windows/Linux) to open Quick Open in **Files** mode with an empty query, the placeholder `Search project files…` and a read-only `@ Files` badge above the search field, so you can jump directly to any canvas, script, or asset file in the current project. Typing `@` for files or `>` for commands still switches modes manually. File results keep the file name and show the relative directory middle-elided beside it; hovering the name or directory shows the full relative path, and matching text is emphasized.

Quick Open and the file tree open supported images, videos and audio in the media viewer. Other recognized binary files are revealed in your system file manager.

![Quick Open file picker overlay in Openflow](../assets/screenshots/en/quick-open.png)

---

## Troubleshooting

Every red error banner and error toast has a copy icon button on the right that copies the full error text. You can also select the text in either one with the pointer and press `Cmd/Ctrl+C`.

### Missing or Rejected API Keys and Credential File Errors

- **Symptoms**: `The provider rejected the key. Update it in provider settings.`, `The search service rejected the key.`, or `The local credentials file is unavailable or cannot be read.`
- **Resolution**:
  1. Open **Settings > Text models**, **Settings > Media models**, or **Settings > Connectors** and re-enter the API key. Remember that leaving the **API key** field blank keeps the previously stored value. For a plugin provider that declares an authentication scheme, enter the raw key without a `Bearer ` prefix; Openflow adds the scheme and strips a stored prefix once.
  2. Check that the local credentials file exists and that your user account can read and write it: macOS `~/Library/Application Support/Openflow/credentials.json`, Windows `%LOCALAPPDATA%\Openflow\data\credentials.json`, Linux `${XDG_DATA_HOME:-~/.local/share}/openflow/data/credentials.json`. Fix the file owner or permissions if needed; only your user should be able to read it.
  3. If the file was edited by hand or truncated and is corrupt, move it aside as a backup and save the key again; Openflow does not overwrite a file it cannot parse. If the disk is full, free space and retry.
  4. After upgrading from an older build, keys from the OS keychain migrate automatically the first time they are read. If a key is still missing, enter it again.

### Disabled Media Provider Source

- **Symptoms**: **Settings > Media models** shows **Source disabled** for the provider, generation nodes using it are not callable, or a save reports `The source for this provider is disabled. Enable its plugin, then save the provider again.`
- **Resolution**:
  1. Open **Settings > Plugins**, find the plugin shown as **Plugin ID** in the provider's details, and enable it. An uninstalled or revoked plugin must be installed and approved again.
  2. Return to **Settings > Media models**. The provider returns to **Ready** or **Needs configuration** after the plugin is active and the settings reload.
  3. If the plugin was uninstalled, its contribution is gone; install the package again before the provider can run. Configured values stay in settings until you save the provider again.
  4. An active generation that was already submitted keeps retrying while the plugin is disabled until you cancel it; after the app restarts it stays **result unknown**. Openflow does not resubmit it; check the provider console before starting a new run.

### Local Provider Connection Refused or Not Confirmed

- **Symptoms**: A plugin media provider that connects to a service on this computer reports `The client address must be http://127.0.0.1 with an explicit port.`, `This provider connects to http://127.0.0.1:{port}. Confirm that you trust this address before saving.`, or its generation fails to connect.
- **Resolution**:
  1. Use an address in the form `http://127.0.0.1:<port>` with the exact port your service listens on. `localhost` is accepted and stored as `127.0.0.1`; `::1`, other IP addresses and host names are rejected.
  2. If the provider asks for confirmation, review the address, turn on **Allow connection to this address**, and save again. Confirming again is required whenever the address or port changes.
  3. Check that the service is running and that the port is not used by another program. Openflow only permits the exact address you confirmed.
  4. If you close Openflow while the provider was waiting for the service to become ready, the task ends as **result unknown** because the last retry may already have reached the provider. Check the provider before starting the task again.

### MP3 Output Unavailable

- **Symptoms**: An audio task fails with `MP3 output needs FFmpeg with the libmp3lame encoder. Set the FFmpeg path in settings, or choose WAV.`
- **Resolution**:
  1. Install an FFmpeg build that includes the `libmp3lame` encoder and make it available on your PATH, or configure its path in the application settings.
  2. Choose WAV output for that model if your FFmpeg cannot encode MP3.
  3. Openflow never saves WAV data with an MP3 name; the task fails instead of returning a file in the wrong format.

### Broken Media Links and Relinking

- **Symptoms**: Media cards or viewer frames show `File not found`, `No read permission`, or `This media was permanently deleted and can no longer be restored.`
- **Resolution**:
  1. Verify that the file was not moved, renamed, or deleted outside Openflow.
  2. If Openflow reports `Openflow does not have permission to perform this operation. Choose the folder again to grant access.`, re-select the project folder via **Open Project…** to refresh OS sandbox permissions.
  3. Check the project **Trash** (`Cmd/Ctrl+Shift+R`) or **Version history** (`Cmd/Ctrl+Shift+H`) if the file was removed inside Openflow.
  4. If a referenced asset was moved externally, re-import it in **Assets** and relink the reference on the affected node.

### Disk Conflicts and Journal Recovery

- **Symptoms**: `The file changed on disk. Reload it or create a checkpoint first.`, `The file changed on disk. Reload it or keep your version.`, or `Git has an unfinished operation. Finish it outside Openflow and try again.`
- **Resolution**:
  1. When an external editor modifies an open script or canvas file, choose **Reload** to adopt the disk version or **Save copy…** / create a checkpoint to preserve your in-memory edits.
  2. If the project folder is tracked by Git and has an unresolved merge, rebase, or cherry-pick in progress, complete or abort that Git operation in your terminal or Git client before retrying version history actions in Openflow.
  3. If an unexpected shutdown interrupted a generation task (`The app closed during generation`), reopen the project and click **Check result** on the generation card to recover from the saved checkpoint without re-charging the provider.

### Crash Detection and Exporting Diagnostics Bundles

- **Symptoms**: The app exits unexpectedly, a background service reports `The background service is unavailable. Restart Openflow and try again.`, or an error banner shows `Error ID {id}`.
- **Resolution**:
  1. Restart Openflow. If an error dialog or notification appears, click the copy button next to the `Error ID` to copy the message, raw error code, and ID for your report.
  2. Open **Settings > Logs & diagnostics**, select an appropriate time range (for example, **Last 1 hour** or **Last 24 hours**), and filter by **Error** or **Warn** to inspect recent events.
  3. Click **Export diagnostics…**, select **All records** (or **Current run**), and click **Export**.
  4. Attach the exported archive (automatically redacted of secrets and API keys) when filing an issue on the Openflow GitHub repository.

### Legacy Project Migration Issues

- **Symptoms**: `This folder uses the legacy project format. Migrate it to a new project instead of opening it in place.`, `Choose a target folder that is separate from the legacy project.`, or `The migrated project still has diagnostics or unresolved media references. Fix them before finishing.`
- **Resolution**:
  1. Choose an empty target directory that is completely separate from the legacy project folder—do not nest the target folder inside the legacy directory.
  2. Resolve every reported diagnostic and missing media reference in the migration checklist before finalizing.
  3. If an adopted output fails validation (`An adopted output does not map to an existing generation node or imported file.`), verify the source asset exists in the legacy folder or re-import it after migration.

### Windows Native Playback Notice

- **Symptom**: Video and audio files do not play inline on Windows.
- **Explanation**: Native in-app video and audio playback is currently supported on **macOS** (AVFoundation) and **Linux** (GStreamer 1.20+), and is unavailable on **Windows**.
- **Workaround**: Click **Play with default app** or **Show in file manager** on any video or audio card to inspect the media in your system player.

### Single-Instance Lock and Multi-Window Tips

- Openflow enforces a single-instance lock per user data directory so background runtimes, SQLite/session stores, and project journals do not collide across duplicate processes.
- Launching Openflow a second time focuses the existing running instance rather than spawning a conflicting process.
- To work across projects cleanly, switch projects from **Home**, **Projects**, or the **Command Palette** (`Cmd/Ctrl+K`), and save open canvases when prompted (`Save changes before closing?`) before closing the window.
- If a crash leaves a stale process holding the lock, close any remaining `openflow` background process in Activity Monitor (macOS), Task Manager (Windows), or `ps`/`kill` (Linux), then relaunch Openflow.

---

**Navigation:** [Previous: Settings and Customization](11-settings-and-customization.md) · [Index](README.md)
