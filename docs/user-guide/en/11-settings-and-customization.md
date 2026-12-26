# Settings and Customization

This chapter walks through all ten sections of **Settings** so you can tailor Openflow's language, visual theme, canvas behavior, assistant instructions, diagnostics, and update preferences.

Open **Settings** at any time by pressing `Cmd+,` (macOS) or `Ctrl+,` (Windows/Linux), choosing **Openflow > Settings** from the menu bar, or clicking **Settings** in the bottom of the sidebar. Click **Back** to return to your previous view.

The Settings sidebar groups its ten sections under **Application** (General, Appearance, Personalization), **Models & extensions** (Text models, Media models, Connectors, Plugins), and **System** (Developer, Logs & diagnostics, About). When the sidebar has keyboard focus, `Up`/`Down` move focus through all ten sections across the three groups and wrap between the first and last; press `Enter` or `Space` to open the focused section.

## Settings Sections Overview

| Section | Purpose |
| --- | --- |
| **General** | Language, appearance mode, media preview, notifications, restore last project, asset folders and canvas connections |
| **Text models** | Language model providers, API keys, model discovery, token limits, and reasoning levels (see [Chapter 10](10-models-connectors-and-plugins.md#text-models)) |
| **Media models** | Image/video/audio providers, balances, cost reminders, and legacy `.ts` provider cleanup (see [Chapter 10](10-models-connectors-and-plugins.md#media-models)) |
| **Appearance** | Style, palette, mode, accent color, interface scale, motion preferences, startup animation, and live preview |
| **Personalization** | Global **Openflow instructions** (`AGENTS.md`) and shared **Local memory** |
| **Connectors** | MCP servers, `.mcpb` bundles, Browser/CDP, Web search, and Web fetch (see [Chapter 10](10-models-connectors-and-plugins.md#connectors)) |
| **Plugins** | Installed plugin list with `id · version` and status badges, failed-plugin retry hints, enable switches, Configure actions that open each plugin's declarative settings page, and uninstall (see [Chapter 10](10-models-connectors-and-plugins.md#plugins)) |
| **Developer** | Gated advanced options, including **Assistant system prompt** overrides |
| **Logs & diagnostics** | Structured log viewer with run scope, time-range, level, and search filters, a summary strip, and redacted diagnostics bundle export |
| **About** | App version, Apache-2.0 license, GitHub repository link, data directory reveal, and auto-updates |

---

## General

**Settings > General** controls core workspace and application preferences.

![General settings page in Openflow](../assets/screenshots/en/settings-general.png)

Use `Preferences` for language, appearance, media preview, notifications, restore last project, and asset folders. The `Canvas` card controls connection animation and highlighting.

| Setting | Description |
| --- | --- |
| **Language** | Choose **Follow system**, **English**, or **简体中文** for menus and controls. |
| **Appearance mode** | Quick switch between **System**, **Light**, and **Dark** (synchronized with **Appearance**). |
| **Media preview** | Choose whether images, video, and audio open in a **Dialog** (default) or in **Full screen**. Switching during a preview does not change this setting. |
| **Assistant notifications** | Toggle desktop notifications for AI assistant activity and completed long-running tasks. |
| **Restore last project on launch** | Off by default. Turn it on to reopen the project you last worked on when Openflow starts; when off, Openflow opens on `Home`. |
| **Expand asset folders** | Automatically expand folder trees when opening the **Asset library**. |
| **Connection animation** | Plays a bright dot once along each `Input` and `Prompt` connection into a card when its generation starts. When this is off or **Reduce motion** is active, the dot does not play; these connections still glow until the generation ends. |
| **Connection highlight** | Choose how canvas connections highlight: **None**, **Theme**, or **Custom**. When **Custom** is selected, enter a `#rrggbb` color; the swatch previews the last valid color and invalid values show `Enter a color as #rrggbb.` |

---

## Text Models and Media Models

**Settings > Text models** and **Settings > Media models** manage all AI model providers, local credentials, model discovery, balance checks, and cost reminders. See [Chapter 10: Models, Connectors, and Plugins](10-models-connectors-and-plugins.md) for complete setup instructions.

---

## Appearance

**Settings > Appearance** gives you fine-grained control over visual density, surface styling, color palettes, accent hues, and motion. Theme cards preview each style, palette, and appearance mode before you apply it.

![Appearance settings page with theme style, palette, appearance mode, and accent controls](../assets/screenshots/en/settings-appearance.png)

### Theme

- **Style**:
  - **Precision** — Crisp, high-density studio surfaces with tight borders.
  - **Tactile** — Softer elevation, subtle depth, and generous hit targets.
- **Palette**:
  - **Graphite** — Neutral cool-gray studio palette.
  - **Paper** — Warm editorial paper-toned palette.
  - **Tide** — Subtle oceanic slate-tinted palette.
- **Appearance mode**: **System** (split light and dark preview), **Light**, or **Dark**.
- Under **Accent color**, choose **Theme default** to clear the accent override, or pick a preset below. For **Custom color**, enter a `#rrggbb` value. The swatch beside the field only previews the color.

| Preset | Hex Value |
| --- | --- |
| **Sky blue** | `#0ea5e9` |
| **Indigo** | `#6366f1` |
| **Violet** | `#a855f7` |
| **Rose** | `#e34b83` |
| **Amber** | `#e89524` |
| **Teal** | `#18a17c` |

### Display and motion

- **Interface scale**: Drag the slider between **85%** and **125%** to scale UI typography and spacing globally.
- **Reduce motion**: Choose **Follow system**, **On**, or **Off** to reduce animations and transitions across the app.
- **Startup animation**: Toggle the launch animation shown when Openflow opens.
- **Reset to default**: Click **Reset to default** to restore factory appearance settings.

---

## Personalization

**Settings > Personalization** lets you shape how the AI assistant behaves across every project and chat session. Both editors support up to **20,000 characters** (`{count} / {max}`) and indicate when you have **Unsaved changes**.

![Personalization settings page with Openflow instructions and Local memory](../assets/screenshots/en/settings-personalization.png)

### Openflow Instructions (`AGENTS.md`)

- Edit **Openflow instructions** (`Describe how Openflow should work for you…`) to supply standing rules, house style guidelines, preferred naming conventions, or workflow habits that apply to every chat.
- Saved changes apply starting with your next message (`Extra instructions and context for every chat. Saved changes apply to the next message.`).
- Reloading while unsaved changes exist prompts you to confirm (`Discard unsaved changes?` -> **Discard and reload**).

### Local Memory

Local memory stores the preferences Openflow remembers across chats. When no memory is saved, the card shows an inline empty state with **Edit memory**; the empty editor shows the placeholder `Describe preferences Openflow should remember…`.

- **Enable local memory**: Use local memory across workspaces. Turning memory off keeps the saved text.
- **Edit memory**: Inspect or edit the saved memory document directly, then click **Save memory**.
- **Danger zone**: Click **Delete local memory…** and confirm (**Delete local memory**) to permanently erase shared local memory and discard any unsaved memory edits. Your **Openflow instructions** are kept intact. The button is disabled with an explanation when there is no saved local memory to delete.

---

## Connectors and Plugins

**Settings > Connectors** configures MCP servers, `.mcpb` bundles, Browser/CDP, Web search, and Web fetch. **Settings > Plugins** lists installed plugins with their `id · version` description and status badge, enable switches, overflow menus and **Configure…** for plugins with a settings page; failed plugins include their retry hint in the row description, and the plugin page opens in place with an **All plugins** back action. The **FFmpeg** row shows **Not available yet** as a dedicated configuration page while Openflow uses FFmpeg and FFprobe from your system PATH (and on macOS also from `/opt/homebrew/bin`, `/usr/local/bin`, and `/opt/local/bin`) for media processing. See [Chapter 10: Models, Connectors, and Plugins](10-models-connectors-and-plugins.md) for installation and removal details.

---

## Developer

**Settings > Developer** is protected behind a confirmation gate (`Enter developer options` -> **Enable developer options**) because overriding internal prompts can alter or break assistant behavior.

### Assistant System Prompt Override

Once unlocked, you can customize the **Assistant system prompt** (leave empty or click **Restore default** to use the built-in prompt):

- Custom prompts **must** retain all three required placeholders:
  - `{{tools}}`
  - `{{guidelines}}`
  - `{{environment}}`
- Openflow validates the prompt on save and rejects overrides that omit any placeholder (`Must keep {{tools}}, {{guidelines}}, and {{environment}} placeholders.`).

![Unlocked Developer settings page with Assistant system prompt override](../assets/screenshots/en/settings-developer-unlocked.png)

---

## Logs & Diagnostics

**Settings > Logs & diagnostics** provides a live, searchable view of structured application logs and a one-click diagnostics bundler for bug reports and troubleshooting.

![Logs and diagnostics settings page with filters and export action](../assets/screenshots/en/settings-logs.png)

### Filtering and Searching Logs

The page title and export action stay fixed at the top, followed by the canvas performance switch, the summary strip, and the labeled filter row. The log table fills the remaining height and is the only scrolling region, with a sticky header.

- **Scope**: **All runs** searches every run stored in the log database; **Current run** limits the table and the summary strip to the current application run.
- **Time range**: **Last 15 minutes**, **Last 30 minutes**, **Last 1 hour**, **Last 24 hours**, or **Last 7 days**.
- **Level**: **All levels**, **Error**, **Warn**, **Info**, **Debug**, or **Trace**.
- **Refresh**: re-runs the active query without changing filters.
- **Search logs**: Filter rows across **Time**, **Level**, **Source**, and **Event**.
- **Clear filters**: Appears in the filter row whenever the scope, time range, level, or search term differs from the default; it resets all of them and re-runs the query.
- **Event column**: Shows the registered event name, or the source file and line (for example `crates/ui/src/state/preferences.rs:126`) for an event without a registered name, so a row still points at the code that wrote it.
- **Expanded row**: Click a row to expand it, or focus the table, select a row with the arrow keys, and press `Enter` or `Space`. The expanded area aligns to the level column with a vertical rule and starts with the **Event** row, which shows the full event or message with a copy button, then lists `run_id`, `session_id`, `task_id`, and `project_id` when present, every captured span (`span.run`, `span.plugin`, …) with its fields, and the sanitized event fields. Each detail row has a copy button that copies its full value and briefly confirms the copy; truncated timestamps, sources, events, detail keys, and detail values show their full text in a wrapped tooltip.

When no rows match the active filters, the empty state names the current scope, time range, level, and keyword, and offers **Clear filters** to reset them all. If the log database has no records yet, it says so instead; if only the default last-hour view is empty, it offers **Show last 7 days**. If the log query fails, the page shows **Could not load logs** with **Try again. If it still fails, restart the app.** and a **Retry** action. If loading older records fails, an inline alert **Could not load older log records. Current rows are unchanged.** offers **Retry** while the already-loaded rows stay unchanged.

### Log Summary and Drill-Down

A summary strip above the table aggregates the rows that match the current scope, time range, and search text:

- **Total**, **errors**, and **warnings**: record counts, with singular forms `1 error` and `1 warning`. The error and warning chips filter by level and show their active state; click the selected chip again to return to **All levels**.
- **Slow operations**: how many rows carry a duration of at least 1000 ms, together with the largest duration. A **Sampled** marker appears when the summary inspected only the newest 5000 matching rows.
- **Top errors** and **Slowest**: each group keeps its label and chips together; click a chip to fill the search box with that error code, event, or operation, and click it again to clear the search box and the filter. When a chip's keyword is the active search, that chip is shown selected. If a group has more than two entries, **Show all** reveals the rest.
- **Pipeline degraded**: appears when the logging pipeline dropped records or failed to write them, with the dropped and failed counts.

### Canvas Performance Logs

Canvas performance records use the `canvas.perf` event family.

- **Detailed canvas performance logs**: off by default. Turn it on to record per-frame canvas timing, graph counts, card layout tiers, text-layout cache hits, thumbnail loads, hit testing, projection and spatial-index rebuilds, the wgpu/CPU render backend and frame-cache hits, R-tree query counts and cost, and minimap render cost at **Debug**/**Trace**; choose `All levels` (which includes `Trace`) or `Debug` in the level filter to see the detail records.
- Gesture summaries, the 60-frame canvas frame summary (frame-time p50/p95/max, visible and culled node counts, the wgpu/CPU/GPUI render backend mix, frame-cache hit rate, R-tree query count, and node layout/measure time), canvas open and save timings, undo/redo and paste/import timings, click-to-inspector and double-click-to-preview latency, and slow-frame or slow-operation warnings are always recorded. A diagnostics export from a normal session therefore still shows what was slow even with the detailed switch off.
- Enter `canvas.perf` in **Search logs** to list only canvas performance records.

### Exporting a Diagnostics Bundle

1. Click **Export diagnostics…** to open the **Export diagnostics** dialog.
2. Choose **Scope** (**All records** or **Current run**) and **Time range**. The dialog shows the destination hint `The bundle will be saved in the exports folder inside the Openflow log directory.` and the automatic redaction note `API keys, authorization headers, and credential values are redacted automatically.`
3. Click **Export**. Openflow writes a compressed diagnostics bundle into the `exports` folder inside the Openflow log directory and displays the filename and included record count (`{count} log records included`). If export fails, the header shows `Export failed. Try again.` beside **Retry export**.
4. Click **Show in Finder** (or **Show in File Explorer** / **Show in file manager**) to locate the bundle.

![Export diagnostics dialog in Settings Logs and diagnostics](../assets/screenshots/en/settings-logs-export.png)

All exported diagnostics bundles pass through **automatic secret redaction**, stripping API keys, authorization headers, and credential values before the archive is written to disk.

---

## About

**Settings > About** displays build metadata, local storage paths, and update controls.

![About settings page with version, data directory, and auto-updates](../assets/screenshots/en/settings-about.png)

- **App information**: Shows the **Desktop** version (`Version {version}`), **Apache-2.0 License**, and a link to the **GitHub repository**.
- **Data directory**: Click **Show in Finder** (macOS), **Show in File Explorer** (Windows), or **Show in file manager** (Linux) to open Openflow's local application data folder.
- **App updates**: Click **Check for updates** to query the release feed via `cargo-packager-updater`. Updates are cryptographically verified with **minisign** before installation:
  - Status progresses through `Checking for updates…`, `Version {version} is available` (click **Download update**), `Downloading {version} · {received} / {total}`, `Version {version} is ready to install` (click **Install update**), and `Installing {version}…`.
  - On Debian/Ubuntu `.deb` installations, Openflow displays `Updates are managed by your system package manager.`
  - If an update fails (`The update failed. Your current version is unchanged.`), your current installation remains intact.

---

**Navigation:** [Previous: Models, Connectors, and Plugins](10-models-connectors-and-plugins.md) · [Index](README.md) · [Next: Shortcuts and Troubleshooting](12-shortcuts-and-troubleshooting.md)
