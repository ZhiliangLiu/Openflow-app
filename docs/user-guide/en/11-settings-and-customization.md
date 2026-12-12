# Settings and Customization

This chapter walks through all ten sections of **Settings** so you can tailor Openflow's language, visual theme, canvas behavior, assistant instructions, diagnostics, and update preferences.

Open **Settings** at any time by pressing `Cmd+,` (macOS) or `Ctrl+,` (Windows/Linux), choosing **Openflow > Settings** from the menu bar, or clicking **Settings** in the bottom of the sidebar. Click **Back** to return to your previous view.

## Settings Sections Overview

| Section | Purpose |
| --- | --- |
| **General** | Language, quick appearance mode, notifications, asset folders, canvas connection visuals, canvas shortcuts, node menu, and default file handlers |
| **Text models** | Language model providers, API keys, model discovery, token limits, and reasoning levels (see [Chapter 10](10-models-connectors-and-plugins.md#text-models)) |
| **Media models** | Image/video/audio providers, balances, cost reminders, and legacy `.ts` provider cleanup (see [Chapter 10](10-models-connectors-and-plugins.md#media-models)) |
| **Appearance** | Style, palette, mode, accent color, interface scale, motion preferences, startup animation, and live preview |
| **Personalization** | Global **Openflow instructions** (`AGENTS.md`) and shared **Local memory** |
| **Connectors** | MCP servers, `.mcpb` bundles, A2A teams, Browser/CDP, Web search, and Web fetch (see [Chapter 10](10-models-connectors-and-plugins.md#connectors)) |
| **Plugins** | Current plugin availability status with shortcut to **Connectors** (see [Chapter 10](10-models-connectors-and-plugins.md#plugins-and-local-models)) |
| **Developer** | Gated advanced options, including **Assistant system prompt** overrides |
| **Logs & diagnostics** | Structured log viewer with time-range, level, and search filters plus redacted diagnostics bundle export |
| **About** | App version, Apache-2.0 license, GitHub repository link, data directory reveal, and auto-updates |

---

## General

**Settings > General** controls core workspace and application preferences.

> **[Screenshot Placeholder: `settings-general`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/settings-general.png`
> - **Capture method:** `ui_snapshot --routes settings-general`
> - **What to show:** Settings > General displaying Preferences (Language, Appearance mode, Assistant notifications, Expand asset folders, Connection animation, Connection highlight) and canvas/handler controls (Canvas shortcuts, Node menu, Default handlers).
> - **Replace this block with:** `![General settings page in Openflow](../assets/screenshots/en/settings-general.png)`

| Setting | Description |
| --- | --- |
| **Language** | Choose **Follow system**, **English**, or **简体中文** for menus and controls. |
| **Appearance mode** | Quick switch between **System**, **Light**, and **Dark** (synchronized with **Appearance**). |
| **Assistant notifications** | Toggle desktop notifications for AI assistant activity and completed long-running tasks. |
| **Expand asset folders** | Automatically expand folder trees when opening the **Asset library**. |
| **Connection animation** | Animate active edges and data flow connections on the canvas. |
| **Connection highlight** | Choose how canvas connections highlight: **None**, **Theme**, or **Custom** color. |
| **Canvas shortcuts** | Customize canvas keyboard shortcuts. Openflow validates bindings automatically and blocks duplicates (`Conflicts with "{other}". Choose another shortcut.`). |
| **Node menu** | Manage which node types appear in the canvas creation menu. |
| **Default handlers…** | Configure default external applications used to open project files and assets. |

---

## Text Models and Media Models

**Settings > Text models** and **Settings > Media models** manage all AI model providers, OS keyring credentials, model discovery, balance checks, and cost reminders. See [Chapter 10: Models, Connectors, and Plugins](10-models-connectors-and-plugins.md) for complete setup instructions.

---

## Appearance

**Settings > Appearance** gives you fine-grained control over visual density, surface styling, color palettes, accent hues, and motion, with a built-in **Live preview** card that updates immediately.

> **[Screenshot Placeholder: `settings-appearance`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/settings-appearance.png`
> - **Capture method:** `ui_snapshot --routes settings-appearance-full`
> - **What to show:** Settings > Appearance showing the Theme section (Style, Palette, Appearance mode, Accent color swatches and custom hex input), Display and motion section (Interface scale slider 85–125%, Reduce motion, Startup animation), Live preview panel, and Reset to default button.
> - **Replace this block with:** `![Appearance settings page with theme, palette, accent, and scale controls](../assets/screenshots/en/settings-appearance.png)`

### Theme

- **Style**:
  - **Precision** — Crisp, high-density studio surfaces with tight borders.
  - **Tactile** — Softer elevation, subtle depth, and generous hit targets.
- **Palette**:
  - **Graphite** — Neutral cool-gray studio palette.
  - **Paper** — Warm editorial paper-toned palette.
  - **Tide** — Subtle oceanic slate-tinted palette.
- **Appearance mode**: **System**, **Light**, or **Dark**.
- **Accent color**: Choose one of six built-in accent presets or enter a **Custom color** in `#rrggbb` hex format (`Enter a color as #rrggbb.`):

| Preset | Hex Value |
| --- | --- |
| **Sky blue** | `#0ea5e9` |
| **Indigo** | `#6366f1` |
| **Violet** | `#a855f7` |
| **Rose** | `#e34b83` |
| **Amber** | `#e89524` |
| **Teal** | `#18a17c` |

### Display and Motion

- **Interface scale**: Drag the slider between **85%** and **125%** to scale UI typography and spacing globally.
- **Reduce motion**: Choose **Follow system**, **On**, or **Off** to adjust animations and transitions across the app.
- **Startup animation**: Toggle the launch animation shown when Openflow opens.
- **Live preview** and **Reset to default**: Inspect your active combination in **Live preview**, or click **Reset to default** to restore factory appearance settings.

---

## Personalization

**Settings > Personalization** lets you shape how the AI assistant behaves across every project and chat session. Both editors support up to **20,000 characters** (`{count} / {max}`) and indicate when you have **Unsaved changes**.

> **[Screenshot Placeholder: `settings-personalization`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/settings-personalization.png`
> - **Capture method:** `ui_snapshot --routes settings-personalization`
> - **What to show:** Settings > Personalization showing the Openflow instructions (AGENTS.md) editor with character counter, Local memory toggle and Edit memory editor, Save memory button, and Danger zone with Delete local memory action.
> - **Replace this block with:** `![Personalization settings page with Openflow instructions and Local memory](../assets/screenshots/en/settings-personalization.png)`

### Openflow Instructions (`AGENTS.md`)

- Edit **Openflow instructions** (`Describe how Openflow should work for you…`) to supply standing rules, house style guidelines, preferred naming conventions, or workflow habits that apply to every chat.
- Saved changes apply starting with your next message (`Extra instructions and context for every chat. Saved changes apply to the next message.`).
- Reloading while unsaved changes exist prompts you to confirm (`Discard unsaved changes?` -> **Discard and reload**).

### Local Memory

- **Enable local memory**: Allows the AI assistant to recall your preferences across workspaces. Turning this toggle off pauses memory usage without deleting the saved text (`Turning memory off keeps the saved text.`).
- **Edit memory**: Inspect or edit the saved memory document directly, then click **Save memory**.
- **Danger zone**: Click **Delete local memory…** and confirm (**Delete local memory**) to permanently erase shared local memory and discard any unsaved memory edits. Your **Openflow instructions** are kept intact.

---

## Connectors and Plugins

**Settings > Connectors** configures MCP servers, `.mcpb` bundles, A2A teams, Browser/CDP, Web search, and Web fetch. **Settings > Plugins** currently displays an unavailable notice with a direct link to the Plugins page and Connectors. See [Chapter 10: Models, Connectors, and Plugins](10-models-connectors-and-plugins.md) for full details.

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

---

## Logs & Diagnostics

**Settings > Logs & diagnostics** provides a live, searchable view of structured application logs and a one-click diagnostics bundler for bug reports and troubleshooting.

> **[Screenshot Placeholder: `settings-logs`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/settings-logs.png`
> - **Capture method:** `ui_snapshot --routes settings-logs-seeded`
> - **What to show:** Settings > Logs & diagnostics showing the Time range dropdown, Level filter, Search logs input, Export diagnostics button, and the log table with Time, Level, Source, and Event columns.
> - **Replace this block with:** `![Logs and diagnostics settings page with filters and export action](../assets/screenshots/en/settings-logs.png)`

### Filtering and Searching Logs

- **Time range**: **Last 15 minutes**, **Last 30 minutes**, **Last 1 hour**, **Last 24 hours**, or **Last 7 days**.
- **Level**: **All levels**, **Error**, **Warn**, **Info**, **Debug**, or **Trace**.
- **Search logs**: Filter rows across **Time**, **Level**, **Source**, and **Event**.

### Exporting a Diagnostics Bundle

1. Click **Export diagnostics…** to open the **Export diagnostics** dialog.
2. Choose **Scope** (**All records** or **Current run**) and **Time range**.
3. Click **Export**. Openflow writes a compressed diagnostics bundle into the `exports` folder inside the Openflow log directory and displays the filename and included record count (`{count} log records included`).
4. Click **Show in Finder** (or **Show in File Explorer** / **Show in file manager**) to locate the bundle.

All exported diagnostics bundles pass through **automatic secret redaction**, stripping API keys, authorization headers, and credential values before the archive is written to disk.

---

## About

**Settings > About** displays build metadata, local storage paths, and update controls.

> **[Screenshot Placeholder: `settings-about`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/settings-about.png`
> - **Capture method:** `ui_snapshot --routes settings-about`
> - **What to show:** Settings > About showing App information (Openflow Desktop, Version, Apache-2.0 License, GitHub repository link, Data directory with Show in Finder button) and the App updates section with Check for updates button.
> - **Replace this block with:** `![About settings page with version, data directory, and auto-updates](../assets/screenshots/en/settings-about.png)`

- **App information**: Shows the **Desktop** version (`Version {version}`), **Apache-2.0 License**, and a link to the **GitHub repository**.
- **Data directory**: Click **Show in Finder** (macOS), **Show in File Explorer** (Windows), or **Show in file manager** (Linux) to open Openflow's local application data folder.
- **App updates**: Click **Check for updates** to query the release feed via `cargo-packager-updater`. Updates are cryptographically verified with **minisign** before installation:
  - Status progresses through `Checking for updates…`, `Version {version} is available` (click **Download update**), `Downloading {version} · {received} / {total}`, `Version {version} is ready to install` (click **Install update**), and `Installing {version}…`.
  - On Debian/Ubuntu `.deb` installations, Openflow displays `Updates are managed by your system package manager.`
  - If an update fails (`The update failed. Your current version is unchanged.`), your current installation remains intact.

---

**Navigation:** [Previous: Models, Connectors, and Plugins](10-models-connectors-and-plugins.md) · [Index](README.md) · [Next: Shortcuts and Troubleshooting](12-shortcuts-and-troubleshooting.md)
