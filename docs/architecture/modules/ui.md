# `ui`

> Priority: P1 · Responsible agent: unassigned · Type: binary crate (executable entry point) · Location: `crates/ui/`

This document is the design and interface spec of `ui`: it defines the content, interaction, states and `AppHandle` calls of every screen per the Figma prototype, and gives the performance budgets of the canvas and AI conversation, the visual and interaction rules, and the acceptance items. Step-by-step implementation is in the [ui task sheet](../../migration/tasks/ui.md).

## Responsibilities

Owns the GPUI interface and executable entry point of Openflow. All business calls go through `AppHandle`.

- **Application shell**: windows, the home shell, the workspace shell, the settings shell, the global command palette, notifications and the error center, native menus, shortcuts, window state, `openflow://` protocol links and single instance.
- **Home**: the home page (creation input, quick start, continue creating, task queue, Agent activity), projects (grid and list, new, open, relocate, remove), the asset library (global asset library, preview, add to canvas), plugins (local plugin management), and the Previz entry.
- **Workspace**: file tabs (preview tabs, pinning and reopening), three center modes of canvas / document / split, the left sidebar (files, outline, assets, skills), the right AI assistant column, the status bar, project-wide search and replace, and project package export.
- **Canvas**: hosts [node-graph](node-graph.md); node cards and the 9 built-in node views; run orchestration and cost reminders; the selection toolbar and selection connection handles; drag and drop, clipboard and undo.
- **Documents**: rich text, source and preview views; save conflicts, external changes and file extension open modes.
- **AI assistant**: session transcript (streaming text, thinking, tool calls, command output, browser panel, patch and command approvals, question forms, plan checklist and review, goal bar, subagents), input box (`@` references, `/` commands and skills, attachments), model and reasoning tiers, context usage, node tool control, conversation history, automation.
- **Settings**: general, text models, media models, appearance, personalization, connectors, plugins, developer, logs and diagnostics, about.
- **Plugin UI**: render a plugin's declarative `UiTree` as GPUI components; composite 3D preview frames.
- **Localization**: `rust-i18n` is the only source of all visible text, including the mapping of every stable error code and stage code.
- **Theme**: resolve and mount `AppTheme` through [theme](theme.md), and read and write theme preferences.
- **Platform**: implement `PlatformPorts`; package and update the interface per platform.

## master reference

Paths are relative to the repository root; view them with `git show master:<path>`. The legacy version is Vue 3 + Element Plus (`apps/web`). Views are not translated file by file: this section lists the behavior retained by each legacy screen; the interface form follows the prototype, and the task sheet splits the behavior into tasks.

Legacy dictionary keys are Chinese source strings (`{0}` is a positional parameter); the i18n table in the task sheet references them in the "Reused legacy key" column.

| Path | Content | Keep | Discard |
|---|---|---|---|
| `apps/web/src/pages/home/index.vue`, `workspacePicker.vue` | Home shell, project opening and creation, folder selection | Sidebar 240 px collapsible to 72 px, automatically collapsing in narrow windows; on open, a missing folder → confirm "Working directory does not exist" (choose again / cancel) → select the folder → reopen at the new location; creating from the creation input requires an empty folder, and an empty folder is written with `画布1.json` (canvas 1) and the message becomes a pending message; choosing a non-empty folder from the "New project" card opens it as an existing project | The server-side directory browsing dialog, mobile workspaces, the hiding rule for the `user` role |
| `apps/web/src/pages/home/pages/home/index.vue` | Home creation input | 3–8 line input, 10 rotating placeholder strings (only the first shown with reduced motion); attachment button, paste, drag in (overlay "Release to add attachments"); images, videos and readable documents, single file ≤ 100 MB and non-empty, text ≤ 400 KB, at most 20; text attachments can "restore to the input box"; model and reasoning tier popover; the 3 most recent projects | None |
| `apps/web/src/pages/home/pages/projects/*` | Project list, project card, cover | Sorted by most recently opened descending; card menu: open, rename (display name only), export project package (file name sanitized, falling back to `Openflow` for Windows reserved names), remove from list (does not delete files, no confirmation); covers load lazily and show a folder icon when there is no image | The cover is taken from the first image under `assets/` in breadth-first order (changed to the most recently modified image) |
| `apps/web/src/pages/home/pages/assets/index.vue`, `apps/web/src/pages/workspace/panels/canvas/components/assetLibrary.vue`, `assetBrowser.vue` | Global asset library | Folder tree, search, local upload (≤ 100 MB), new folder, preview; item menu: insert into canvas, move to, download (changed to reveal in Finder), rename, delete; type filter "All / Images / Videos / Audio / Other" with counts; sequence numbers in multi-select mode and "n items selected"; the "Save to asset library" dialog (file name, output, folder) | The hiding rule for the `user` role |
| The legacy home page's previz folder | Previz home | Previz description, aspect ratio (16:9, 9:16, 2.39:1, 1.85:1, 4:3), duration (auto, 5, 10, 15 seconds), pasted reference images (≤ 4, PNG/JPEG/WebP/GIF, each ≤ 10 MB, 20 MB total), example descriptions, the "My previz scenes" list (rename, remove); generation requires an empty folder | Decorative camera animations; online plugin version checks |
| `apps/web/src/pages/hello/index.vue` | First-launch onboarding | Language selection; the "Configure third-party models" entry; the `helloCompleted` key is preserved as-is | The standalone onboarding route |
| `apps/web/src/pages/workspace/index.vue`, `components/workspaceMenu.vue`, `components/floatingAgent.vue`, `components/canvasToolButtons.vue` | Workspace shell | Leaving the document view saves first and, on failure, prompts and stays; leaving a project with a failed save → confirm "Project not saved" (leave anyway / stay in the project); leaving is blocked while a canvas save is in progress; quitting a project confirms "Quit the current project and return to the home page?"; tool buttons: add node, move / hand toggle, search nodes, asset library, help (tutorial, feedback links) | The 7 canvas layout modes `general.canvasLayoutMode` (the key is preserved as-is); dragging and position of the floating Agent; blocking mouse side buttons |
| `apps/web/src/pages/workspace/panels/document/index.vue`, `documentSession.ts`, `extensions.ts`, `components/{editorTab,extView,editorEmpty,openWithDialog}.vue` | Document workspace | Preview tabs (a single click previews and replaces an unmodified preview tab in the same group; a double click, edit or "Keep open" pins it); tabs with the same name show the parent path; `TabAction`: close, close others, close to the right, close all, reopen closed (at most 20), keep open; auto-save 400 ms after editing stops; on conflict "Load disk version" (confirm), "Save a copy" (does not overwrite an existing name), "Retry"; re-read unmodified tabs when the window gains focus; `documentExtensions` suffix → file extension, opening directly with a single candidate or a default, otherwise "Choose an open method"; canvas `.json` is not opened as text | Dockview arbitrary splits (changed to a fixed document / canvas split); `openflow:documentLayout:<dir>` storage (changed to `ui.workspace_layouts`) |
| `apps/web/src/pages/workspace/panels/document/components/fileTree.vue` | File tree | New file (default `文档.md`), new folder, refresh; filter debounced by 200 ms, matching file names, paths and canvas node names; locate the current tab; multi-select and batch copy, cut and delete (progress "n / m items done"); virtualized rows; folders first, then by suffix and name; canvas files expand to nodes (including group hierarchy); the `assets/<node ID>` directory shows the node name plus 8 ID characters; single click to preview, double click or Enter to open; arrow keys, Home/End, Space, ⇧F10, ⌘C/X/V, F2, Delete; drag to move, hover 650 ms to expand; context menu (focus on canvas, open with…, new file…, new folder…, reveal in Finder, copy, cut, paste, copy relative / absolute path, rename, delete); copy names "name copy", "name copy 2"; deletion always confirms; expansion state is saved per project | Mobile row heights |
| `apps/web/src/pages/workspace/panels/document/components/quickOpen.vue`, `workspaceSearch.vue` | Quick open and full-text search | Quick open: scans at most 10000 items, all words must match, prefix matches first, at most 100 shown; full-text search: literal match, case-sensitivity option, limits (1000 files, 20 MiB, 500 matches, 2 MiB per file), cancellable, "line:column" and snippets grouped by file; replacement previews the diff first, verifies each file against the expected text, can be stopped, and completed files are not rolled back | None |
| `apps/web/src/pages/workspace/panels/canvas/index.vue`, `canvasHost.vue`, `components/*` (`nodeMenu`, `canvasControls`, `selectionToolbar`, `nodeSearch`, `canvasMenu`, etc.) | Canvas panel | Empty states (no canvas, no nodes "Double-click the canvas to generate nodes freely" with quick generation buttons, no nodes in the viewport "Return to nodes"); add node menu (triggered by double click, right click, Tab, or dropping a port on empty space; a port trigger lists only compatible types and connects automatically); the node menu tree `general.nodeMenu`; node search; operations on selection, nodes, edges and groups; selection connection handles; "Undo arrange" after arranging the canvas; 16 px grid snapping, show / hide edges and minimap; zoom 20%–800%; related edge highlighting and animation (paused while the view moves); clipboard and drag-and-drop rules; tasks of open canvases keep running in the background | Vue Flow, IntersectionObserver mounting strategy, the `will-change` compositing switch, provider balance badges (balance moves to the media model details in settings) |
| `packages/nodeScaffold`, `packages/nodeShared/src/{useNodeGeneration.ts,useNodeReferences.ts,components/mediaHistory.vue}`, `packages/nodes/*/src` | Node scaffold, generation flow, references, history and the 9 built-in nodes | Node title bar (icon, double-click name to rename, title details, refresh / remove / more), the top toolbar and bottom parameter panel when selected, the processing overlay and "Cancel processing"; generation state (preparing, quote and cost confirmation, running, succeeded, failed, reviewing task, result unknown); reference order `data.referenceOrder` and `{{ref N}}` prompt markers; history 20 items per page with "Set as current result"; ports, parameters and tools of each node are in [Built-in nodes](#built-in-nodes) | UMD remote script loading |
| `apps/web/src/components/generationCostDialog.vue`, `components/videoPlayer.vue` | Cost reminders and the video player | Confirm when the quote exceeds the reminder threshold ("{0} cost reminder", estimated cost, editable reminder value, "Do not remind me again for this provider", cancel, continue generating); one request at a time, batch requests confirmed once by the total quote; player: play, progress, volume, speed, full screen; Space, ←/→ ±5 seconds, ↑/↓ volume | Artplayer |
| `apps/web/src/components/agent/**`, `apps/web/src/components/messageMarkdown.vue`, `markdownImage.vue`, `modelPopover.vue`, the legacy scene node's `agentConversation` components | AI conversation | See the behavior list in [AI assistant](#ai-assistant): new session, rename (1–80 characters), delete (not when only one remains), branch, subagents; slash commands; queueing and steering; edit and resend, delete, copy, stop, compact; plan review, goal bar, automation bar; tool cards and dedicated cards; mention and skill menus; attachment rules; context usage; model and reasoning tiers; question card forms; Markdown chunked at 8 KB with only the last chunk redrawn; within 48 px of the bottom counts as following | lodash throttling, vue-virtual, browser speech recognition |
| `apps/web/src/components/settings/**` (`general`, `languageModel`, `mediaModel`, `pluginMarket`, `personalization`, `developer`, `about`) | Settings | Fields and keys per [Settings sections](#settings-sections); changes save immediately, with revision-based conflict detection ("Settings were updated; reload before saving") | Code editing of `.ts` providers, AI-generated providers, the debug panel (`providers` no longer executes TS providers); the simulated platform, persistent browser cache and DevTools in developer options |
| `packages/i18n/src/locales/{en,zhCn}.json`, `packages/nodeShared/i18n/{en,zhCn}.json`, `packages/nodes/*/i18n/{en,zhCn}.json` | Host and node dictionaries | Reused keys and text, placeholder rules | The Vue conversion and extraction mechanism |
| `start`, `openUrl` and `restoreInstallRegistration` in `apps/desktop/src/index.ts`; `parseInstallUrl` in `apps/desktop/src/protocol.ts`; `apps/desktop/scripts/packageMacPkg.ts`, `apps/desktop/scripts/packageLinux.ts`, `apps/desktop/installer/installer.nsi` | Menus, installation, legacy data directory and protocol registration | Native menu shortcuts, the cold-start link queue, preserving existing `openflow://` registrations, signing and notarization | Electrobun, WebView, the runtime launcher |

### Intentional differences from master

| Difference | Rationale |
|---|---|
| The floating Agent window becomes an "AI assistant" column docked on the right of the workspace, resizable and collapsible | Prototype B1; the conversation and canvas are visible at the same time, and a long session does not cover the canvas |
| The settings dialog becomes a full-page settings shell (sidebar + section pages) | Prototype series D; model tables and log tables need the full page width |
| The first-launch onboarding page becomes the welcome empty state of the home page (A5) | Prototype A5; a separate onboarding route is no longer maintained |
| The global command palette (⌘K) merges the legacy `quickOpen`, node search and workspace search entries | Prototype A7; one entry searches projects, files, assets, skills and commands |
| Logs and diagnostics become a settings section, offering a query table and diagnostic bundle export | Prototypes D6–D8; the legacy version had no log panel |
| Canvas "Run", "Run from here" and "Only this node" run nodes in edge topological order | Prototype B1; the legacy version could only generate node by node, and orchestration is provided by [app](app.md#canvas-run-orchestration) |
| The home task queue and Agent activity come from the task center and pending interactions | Prototype A1; the legacy home page had no cross-project task view |
| The project card status shows only the running or pending-review task count of the currently open project | Statuses such as "completed" and "draft" have no source in local data |
| Arbitrary splits in the document area become a fixed "document + canvas" split | The tab row and segmented control of prototypes B1 and C2; two views side by side already cover the main use of the legacy split |
| The 7 canvas layout modes are merged into the prototype's single layout | The prototype has only one layout; `general.canvasLayoutMode` is preserved as-is and not read |
| The language selection and "Configure third-party models" of the onboarding page are merged into A5 and the home page | A5 offers language selection in the top right; without an available text model, A5 and the home creation input show "Configure a text model to start creating" and link to settings |
| Voice input depends on local speech recognition | The legacy version used browser speech recognition; the native application shows the microphone entry only after [local-models](local-models.md) provides speech recognition |
| Theme light/dark switching is an instant single-frame switch | The legacy version used a circular reveal mask on the web; native GPUI single-frame redraw guarantees the next frame takes effect with no full-screen offscreen capture cost, and `ui.startupAnimation` is kept for a light entrance of the cold-start first screen |

### Not migrated

The account, balance and sign-out of `apps/web/src/pages/home/homeAccount.vue` (its "Settings" and project home links are kept in the menu and "About"); `components/settings/panels/multiTenant/**` (multi-tenancy); `components/settings/panels/mcp/**` (Openflow as an MCP server; inbound services are not migrated); inbound A2A settings (`a2aSettingsDialog`); the online plugin marketplace, `modelInstallDialog` and the community "Explore"; the simulated platform, persistent browser cache and DevTools in developer options (web-only); code editing, AI generation and the debug panel of `.ts` media providers (alternatives are in [providers provider migration](providers.md#provider-migration)). The "Explore" item in the prototype sidebar is not implemented; "Plugin marketplace" is implemented as a local "Plugins" management page whose entry label is "Plugins".

## Boundaries (what this module does not do)

- **Contains no business logic**: canvas rules, saving, generation, the topology and stop rules of run orchestration, and the Agent loop are all in `app` and the business crates; `ui` translates user operations into `AppHandle` calls and translates `AppEvent` and snapshots into view state.
- **Does not depend on business crates directly**: business types are obtained through `app` re-exports.
- **Does not write disk**: interface preferences are saved through `AppHandle::update_settings`; `ui` does not use `std::fs` to read or write user data. Media files are read only from verified sources returned by `app` (such as `ProjectFileSource`).
- General-purpose controls use GPUI Kit; canvas and rich-text controls use [node-graph](node-graph.md) and [rich-text](rich-text.md).
- There are no accounts, tenants, online marketplaces or community pages.

## Allowed dependencies

Internal: `app`, `logging`, and `library/node-graph`, `library/theme`, `library/rich-text`. Business data is passed in through `app`'s interfaces and re-exports. The Bevy editor of Previz and its assembly are in [previz](previz.md#process-and-window). Third-party:

| Purpose | Choice | Notes |
|---|---|---|
| UI | GPUI Kit and the matching GPUI release | Checked 2026-12-07: `gpui-kit 0.12.0` resolves `gpui-pre 0.3.15`. Workspace dependencies disable default features and enable `gpui-pre`, `component` and `x11`; `ui` additionally enables `assets` (Lucide icons) and `syntect` (code block highlighting), and dev-dependencies enable `test-support`. GPUI types are always obtained through Kit re-exports. See the [installation documentation](https://gpui-kit.com/docs/installation/) |
| Async runtime | `tokio` | Creates a multi-threaded runtime and hands it to `app` with `AppConfig::with_runtime`; the GPUI thread does not enter that runtime |
| Localization | `rust-i18n` | Checked 2026-12-08: reuses the workspace lockfile `4.2.4`; `i18n!("locales", fallback = "en")`, entry files at `locales/` in the crate root, `_version: 2` format with both `en` and `zh-CN` in each file, merged at compile time across files |
| Thumbnail decoding | `image` | Checked 2026-12-08: reuses the workspace lockfile `0.25.10` (same source as the GPUI bitmap pipeline); used by background threads to decode and scale canvas and asset thumbnails |
| System dialogs | `rfd` | Checked 2026-12-08: `0.18.0` (with `xdg-portal`, MIT, see [migration plan §3](../../migration/MIGRATION_PLAN.md#3-module-migration-and-dependency-selection)); select files, folders and save locations, implementing `Dialogs` |
| Native menus | GPUI `cx.set_menus`, GPUI Kit `menu::AppMenuBar` and `native_menu::NativeMenu` | The macOS native menu bar, the Windows and Linux application menu bar fallback, and platform-native context menus; shortcut bindings must come before `cx.set_menus` |
| Single instance | `interprocess`, `rustix` | `interprocess = 2.4.11` (0BSD OR Apache-2.0); `rustix` is used only for verifying the peer's effective user on Unix. The endpoint accepts only per-user local connections, bounded typed launch forwarding and receipt confirmation; no TCP listener is opened |
| Secrets | `keyring` (used by `app`) | Checked 2026-12-08: `4.2.0` (MIT OR Apache-2.0). API keys are stored in the local credentials file by `app`; `keyring` is used only to read and remove legacy entries. `ui` does not access secrets directly |
| Packaging | `cargo-packager` and its updater | Installation, updates and the legacy data root are in [migration plan §3.2](../../migration/MIGRATION_PLAN.md#32-distribution-and-legacy-data-directories); update checks and signature verification are in `app` |

Use `cargo tree -d` and `cargo metadata --locked` to confirm that packages exchanging `Entity`, `App`, `Window` or `AnyElement` resolve to the same GPUI source and version. Do not introduce `gpui-shell` or any other JS runtime.

## Design

### Prototype and design source

The design source is the Figma file `Openflow` (file key `DoruiFxLIlXrBfCn0tEFkG`):

- `Theme / 05 · Screens`: every screen, each in a Graphite dark and light version. Interface form, text, spacing and states follow it.
- `Components`: the component library and `Screen Components` (`Project/Card`, `Project/TableRow`, `Asset/GridItem`, `Agent/ToolCall`, `Agent/PatchApproval`, `Agent/Todo`, `Settings/ProviderRow`, `Settings/ModelRow`, `Settings/LogRow` and settings table rows), `06 · Component Variants` (variants, sizes and states of Button, Input, Select, Checkbox, Radio, Switch, Segmented, Tabs, Tag, Kbd, Alert, Menu, Table) and Lucide icons.
- Size tiers `xs/sm/md/lg` are annotated at rem = 16px; Precision defaults to `sm` and Tactile to `md`, see [theme size tiers](theme.md#size-tiers).

Sample data in the prototype (project names, model names, task counts) is only for layout; all interface data comes from `app`.

Prototype frame index (node ID, dark / light):

| Screen | Name | Dark | Light |
|---|---|---|---|
| A1 | Home | `34:14089` | `39:20028` |
| A2 | Projects · grid | `39:14983` | `39:20882` |
| A3 | Projects · list | `39:15230` | `39:21028` |
| A4 | New project | `39:15515` | `39:21204` |
| A5 | Welcome | `39:15658` | `39:21372` |
| A6 | Projects · empty state | `39:15837` | `39:21437` |
| A7 | Global command palette | `39:16025` | `39:21527` |
| A8 | Projects · folder already has content | `40:28599` | `41:29140` |
| B1 | Workspace · canvas + AI assistant | `34:14284` | `39:20219` |
| B2 | Workspace · add node | `37:14669` | `39:21744` |
| B3 | Workspace · run result pending review | `41:29511` | `41:30359` |
| C1 | Documents · rich text | `39:16243` | `39:22058` |
| C2 | Document and canvas split | `39:16476` | `39:22193` |
| C3 | Documents · save conflict | `39:16801` | `39:22445` |
| C4 | Asset library | `39:17051` | `39:22712` |
| C5 | Asset preview · image | `39:17346` | `39:22876` |
| C6 | Asset preview · video | `39:17532` | `39:23062` |
| C7 | Asset dropped into canvas | `39:19456` | `39:23245` |
| C8 | Documents · confirm overwriting the disk version | `41:28714` | `41:29913` |
| C9 | Assets · added to canvas | `41:30805` | `41:31402` |
| C10 | Documents · saved | `41:31146` | `41:31743` |
| C11 | Document split · disk version loaded | `41:31999` | `41:32315` |
| D1 | Settings · text models overview | `39:17715` | `39:23548` |
| D2 | Settings · edit provider | `39:17982` | `39:23662` |
| D3 | Settings · edit model | `39:18129` | `39:23809` |
| D4 | Settings · appearance | `39:18279` | `39:20508` |
| D5 | Settings · connectors | `39:18626` | `39:23959` |
| D6 | Settings · logs and diagnostics | `39:19021` | `39:24055` |
| D7 | Settings · export diagnostic bundle | `39:19286` | `39:24174` |
| D8 | Settings · diagnostic bundle exported | `39:19732` | `39:24316` |
| D9 | Settings · add MCP server | `39:19864` | `39:24446` |
| D10 | Settings · failed to fetch model list | `41:29356` | `41:30226` |
| D11 | Settings · model list fetched | `41:32631` | `41:32740` |
| D12 | Settings · text models | `45:37417` | `45:37796` |
| D13 | Settings · media models | `45:37596` | `45:37963` |
| D14 | Settings · text models · edit V3 | `45:41283` | `45:41759` |
| D15 | Settings · text models · DeepSeek Flash | `45:38181` | `45:39732` |
| D16 | Settings · text models · saved | `45:38348` | `45:39899` |
| D17 | Settings · media models · image | `45:38516` | `45:40067` |
| D18 | Settings · media models · video | `45:38677` | `45:40228` |
| D19 | Settings · media models · audio | `45:38847` | `45:40398` |
| D20 | Settings · media models · configure video provider | `45:41525` | `45:42001` |
| D21 | Settings · media models · video configured | `45:39008` | `45:40559` |
| D22 | Settings · media models · image details | `45:39179` | `45:40730` |
| D23 | Settings · media models · audio details | `45:39360` | `45:40911` |
| D24 | Settings · text models · edit Flash | `45:41404` | `45:41880` |
| D25 | Settings · media models · all (configured) | `45:39541` | `45:41092` |
| D26 | Settings · media models · configure provider | `45:41640` | `45:42116` |
| D27 | Settings · text models · OpenRouter | `49:45352` | `49:45917` |
| D28 | Settings · media models · OpenAI | `49:45507` | `49:46072` |
| D29 | Settings · media models · Colab | `49:45595` | `49:46160` |
| D30 | Settings · media models · MiniMax | `49:45686` | `49:46251` |
| D31 | Settings · media models · Colab configured | `49:45774` | `49:46339` |
| D32 | Settings · media models · configure Colab | `49:46686` | `49:47376` |
| D33 | Settings · text models · configure OpenRouter | `49:46794` | `49:47484` |
| D35 | Settings · media models · configure OpenAI | `49:46962` | `49:47652` |
| D36 | Settings · media models · configure MiniMax | `49:47067` | `49:47757` |
| D37 | Settings · text models · edit OpenRouter model | `49:47862` | `49:48851` |

The prototype has no D34. Screens the prototype does not draw (general, personalization, plugins, developer, about, automation, conversation history, video and audio nodes, Previz, the plugins page) follow the same shell, component and spacing rules.

### Information architecture and routing

```
Window（gpui_kit Root）
 └ AppShell（theme, language, global shortcuts, notifications, error center, command palette）
    ├ HomeShell（Sidebar ＋ routed page: home / projects / assets / plugins / Previz）
    ├ WorkspaceShell（TitleBar, tab row, left sidebar, center area, AI assistant column, StatusBar）
    │   center area: CanvasPanel ｜ DocumentPanel ｜ split（DocumentPanel ＋ CanvasPanel）
    └ SettingsShell（Sidebar: back ＋ sections; section pages）
```

The `Route` enum is the only state of interface routing: `Home`, `Projects`, `Assets`, `Plugins`, `Previz`, `Workspace`, `Settings(SettingsSection)`.

- At startup, with no open project and an empty recent list, go to the A5 welcome; with recent projects, go to the home page; when `app` restored the last project, go to the workspace.
- Opening a project goes to `Workspace`; the "Projects" entry at the left of the workspace tab row returns to `Projects` with the project kept open, and "Recently opened" in the sidebar or ⌘K returns to the workspace.
- Settings is entered from the sidebar gear, ⌘, or the menu, and "Back" returns to the route from which it was entered; re-entering settings opens the last visited section.
- Route changes preserve each page's scroll position, filters and selection (in-process).

### Shell

The title bar separates the project 「版本历史」 (version history) and the assistant 「对话历史」 (conversation history). Version history offers comparison and file / project restore, and the trash shows media usage and expiry state. Tab collapsing and focus in narrow windows follow the [semantic interaction flow](project-model.md#user-experience-and-interaction-flows).

**Home shell (A1–A8, C4–C6)**: GPUI Kit `Sidebar`. Combine it with the content area using `h_flex().items_stretch().size_full()` to prevent the top bar from being clipped by a full-height column under the default centered alignment; set `flex_1().min_w_0().min_h_0()` on the content area. The sidebar is 240 px wide, can be manually collapsed to 72 px, and collapses automatically when the window is narrower than 900 px; switching navigation groups returns the content area to the top; repeated submission is disabled while a project is opening or being created.

| Area | Content | Data |
|---|---|---|
| Top | Openflow logo; search button "Search projects, assets, commands" (implemented as a `Button`; clicking or focusing opens the command palette) | — |
| Navigation | Home, projects (count), assets (count), plugins, Previz | Project count = number of `list_projects` entries; asset count = total entries of the global asset library root |
| Recently opened | The 5 most recent projects, with a status dot on the current project (accent color when it has running tasks, warning color when it has pending-review tasks) | `list_projects`, `AppSnapshot::tasks` |
| Bottom | "Local workspace" and local model status (idle / running / downloading n%), settings gear | Local model status shows "Local models · not enabled" until [local-models](local-models.md) is integrated |

**Workspace shell (B, C1–C3, C7–C11)**: combine the three columns and the split with `h_resizable` plus `items_stretch()`, and give each scrollable panel its own `Scrollable` (padding inside the scroll container so scrollbars hug the panel edges). Flush and save before leaving the document view, and on failure show a prompt and stay; flush and save documents and canvases before leaving a project, block leaving while a canvas is saving, and show the `AlertDialog` "Project not saved" on save failure ("Leave anyway" through `close_project_discarding_unsaved` / "Stay in project"). Quitting a project confirms through the menu "Quit the current project and return to the home page?" (keeping currently saved content).

| Area | Content | Behavior |
|---|---|---|
| Title bar (`TitleBar`) | Breadcrumb "project / directory / file", save state `Tag`, history, share, run | Keep the window drag region; breadcrumb segments are clickable and locate the corresponding directory in the file tree; save state: saved, unsaved, saving, save failed, conflicted, and clicking the failed or conflicted state opens the corresponding handling; "History" opens the conversation history of the AI assistant; "Share" exports the project package (`project_export_file_name` generates a suggested name → `select_save_file` → `export_project`, the task enters the queue, and the completion notification offers "Reveal in Finder"); "Run" runs `run_canvas(All)` on the current canvas and is disabled when the center area is not a canvas |
| Tab row (`TabBar`) | The pinned "Projects" entry, file tabs, "+", the segmented control on the right "Canvas / Document / Split" | Tabs show the icon, file name, the parent directory name when names collide (the root directory shows "Workspace"), an unsaved dot and a close button; a single click in the file tree opens a preview tab (replacing the current unmodified preview tab), and a double click, edit or "Keep open" pins it; middle click or ⌘W closes; drag to reorder; context menu: close, close other tabs, close tabs to the right, close all tabs, reopen closed tabs (stack depth 20, ⌘⇧T), keep open; "+" menu: new canvas, new document, open file; the segmented control switches the center mode; in split mode the left is the most recent document tab and the right the most recent canvas tab; selecting a tab of one kind switches to the corresponding mode automatically |
| Left sidebar | Files, outline, assets, skills, Library | The Library supports entities, docs and generation nodes, remembers its width separately, and uses the shared selection and media thumbnails. |
| Center area | Canvas, document or split | Split ratio adjustable; double-click the divider to restore 1:1 |
| Right sidebar | Tabs: Inspector, AI assistant | 320–640 px, default 400, ⌘J collapses or expands. Creating, double-clicking or selecting a `ref` card switches to the Inspector; a turn already running in the assistant continues without taking focus. |
| Status bar (`StatusBar`) | Left: save state, task summary ("n tasks running", "n tasks pending review"; click opens the task queue overlay); right: for a canvas "n nodes · m edges" and the zoom ratio, for a document "Rich text · saved" or "Markdown · UTF-8 / UTF-16" | Counts come from the projection and do not re-traverse the document; state changes are announced to assistive technology by `LiveRegion` |

Left sidebar tabs:

- **Files**: header actions: new file (default `文档.md`), new folder, refresh; tool row: filter box (200 ms debounce, recursively matching file names, paths and canvas node names), quick open, full-text search (⌘⇧F), locate the current tab, multi-select toggle (in multi-select, a batch bar shows "n items selected": copy, cut, delete, and batch operations report "n / m items done"). Virtualized rows, folders first, then sorted by suffix and name; canvas files expand to nodes (including group hierarchy); the `assets/<node ID>` directory shows the node name plus 8 ID characters. A single click previews and expands, a double click or Enter opens pinned; drag to move into a folder, hovering 650 ms expands automatically, and dropping into its own subtree is prohibited; keyboard support for arrow keys, Home/End, Space, ⇧F10, ⌘C/X/V, F2, Delete; context menu: focus on canvas, open with…, new file…, new folder…, reveal in Finder, copy, cut, paste, copy relative / absolute path, rename, delete (always confirms; copies are named "name copy", "name copy 2"). Expansion state is saved per project in `ui.workspace_layouts`. A collapsible outline section for the current tab is attached at the bottom (for a canvas "nodes · canvas name" with status dots, for a document the heading hierarchy).
- **Outline**: a full-height view of the current tab's outline. A canvas lists nodes by group hierarchy and a document lists headings; clicking locates (canvas `center_on`, document scrolls to the heading). Both use virtual lists.
- **Assets**: a browser of the project `assets/` and the global asset library: breadcrumb, type filter (all / images / videos / audio / other, with counts), grid, search, local upload, new folder, preview; item menu: insert into canvas, move to, reveal in Finder, rename, delete; items can be dragged to the canvas (C7), or "Add to canvas" places them at the viewport center (C9). The default folder tree expansion is controlled by `general.assetFoldersExpanded`.
- **Skills**: the list from `list_skills`; clicking inserts `/skill:<name>` into the AI assistant input box.
- **Library**: the semantic objects with an ID in the project (entities, docs, generation nodes), a category filter, Chinese and Pinyin search, a virtualized thumbnail grid and a quick-create row at the top; the width is remembered separately (default 280, 220–420). See the [semantic interaction flow](project-model.md#user-experience-and-interaction-flows). The project part of the 「素材」 (Assets) tab browses `media/imports/` and covers raw media files only.

**Settings shell (D)**: "Back" and the title "Settings" at the top of the sidebar; sections in order: general, text models, media models, appearance, personalization, connectors, plugins, developer, logs and diagnostics, about. Section pages use GPUI Kit `SettingPage`, `SettingGroup` and table components, following the layouts of prototype series D.

**Command palette (A7)**: GPUI Kit `Command`, opened by ⌘K on any route (the workspace also supports ⌘P to open directly in file mode). File scanning is limited to 10000 items, all words must match, prefix matches come first, and at most 100 are shown. Result groups: projects (`list_projects`), files and canvas nodes of the current project, assets (matching names in the global asset library), skills, commands (new project, open project, new canvas, project full-text search, open settings section, switch theme, export project package, run canvas, etc.). The bottom hint is "↑↓ select ↵ open Esc close". The prefix `>` searches only commands, `@` only files, `#` only nodes of the current canvas (selecting one focuses the node and calls `GraphController::fit_with_max_zoom` with 0.4 margin and maximum zoom 1.4). On opening it first shows recently used entries, and each collection group has a clear title and is not mixed.

**Notifications and the error center**: all errors go through the `ErrorCenter` entity: recoverable errors are shown as notifications with action buttons (retry, reload, save as, open settings); blocking errors (corrupt settings, project in use) are shown as dialogs; capability degradation (`unavailable_capabilities`) shows a warning icon on the right of the status bar, and clicking it lists each item. Errors with the same code and the same object are merged into one entry with a count within 5 seconds.

### Home and projects

The A4 creation form of a semantic project reuses the existing dialog and field components and collects the name, an optional description, an authorized empty directory, aspect ratio, resolution, frame rate and content language; creative defaults are 16:9, 1080p, 24 fps and the current interface language. The pending creation instruction is independent of the project description. An invalid input shows the reason on the corresponding field, and a failed creation keeps the input. A1 「继续创作」 (continue creating) and the A2 project card show the manifest name, description and cover; when the cover is unavailable, the `CoverArt` generated from the project ID is reused. Renaming in A2 writes the manifest `name`, and when a duplicate ID is detected on opening it shows 「作为副本打开」 (open as a copy) and, where applicable, 「重新定位原项目」 (relocate the original project). Open tabs, workspace panel widths and the canvas viewport read and write local project state through `app`. Storage and error handling are in [project directory and manifest](project-model.md#project-directories-and-the-manifest). When a legacy project is opened, the application refuses it before any write and the dialog offers 「用 AI 迁移到新项目」 (migrate to a new project with AI); after an empty directory is chosen, the new project and the migration assistant open, and the legacy directory is a read-only source in both the interface and the tools.

**A1 Home**:

- The greeting is morning / afternoon / evening by local time; the subtitle is fixed text.
- The "⌘K command palette" hint button opens the command palette when clicked.
- Creation input: a 3–8 line multiline input, 10 rotating placeholder strings (honoring "reduce motion", which shows only the first); an attachment button (`Dialogs::select_file`), paste and drag in (the drag overlay reads "Release to add attachments"), allowing images, videos and readable text/documents, single file ≤ 100 MB and non-empty, text ≤ 400 KB, at most 20, and text attachments can "restore to the input box"; project selection (defaults to the current project, with "New project" selectable); model selection (text model and reasoning tier, from `text_provider_settings`; without an available text model it shows "Configure a text model to start creating" and jumps to the text model settings); "Start creating".
  - Choosing an existing project: opens the project and sends the message and attachments as the first message of the AI assistant.
  - Choosing a new project: goes to A4 with the initial instruction prefilled from the input, requiring an empty folder (written with `画布1.json`, canvas 1); after creation, sends through `take_pending_agent_message`.
- The "Try" prompt block fills the input box when clicked and does not send immediately.
- Quick start, 4 cards: "Blank canvas" = new project (A4, no initial instruction); "Novel → storyboard", "Character setting collection", "Image to video" = fill the input box with a built-in prompt template and focus it. The template text is an i18n key.
- Continue creating: cards of the 3 most recent projects (`Project/Card`): cover, name, "canvas count · last opened time", with the current project also showing running and pending-review task counts; "All projects" goes to A2.
- Right column "Task queue": non-terminal tasks in `AppSnapshot::tasks`, showing stage text (`task.stage.<code>`), a progress bar and a cancel button; next to the title is the count "n running". Terminal tasks move to Agent activity.
- Right column "Agent activity": the 20 most recent: Agent run completed (session name · change summary), awaiting approval (click jumps to the approval card of the corresponding session), failed (error text · "Retry"), result pending review. Filter "All / Needs attention".
- The "Tips" card rotates shortcut hints; it can be dismissed, and the dismissed state is stored in `ui.home.tips_dismissed`.

**A2 / A3 Projects**: the toolbar "Open project…", "New project…", search, sort (last opened / name), and grid and list toggle (`ui.projects.view`). The grid uses `Project/Card` and the list uses `Project/TableRow` (name, content summary, status, last opened). Pagination of 12 items per page. Row menu: open (when the directory is missing, the dialog "Working directory does not exist" offers "Choose again…" and "Cancel", and after choosing a new directory calls `relocate_project` to reopen), rename… (`rename_project`, which changes only the registered display name and not the directory, and rejects blanks), export project package… (the currently open project goes through `export_project` and an unopened project through `export_registered_project`, with the suggested file name sanitized by `project_export_file_name`), reveal in Finder, relocate… (when the folder is missing the project card shows "Folder not found" and makes this the primary action), delete project… (a destructive dialog showing the folder path and an unchecked-by-default "Also move the project folder to the Trash" checkbox; unchecked removes only the registration and keeps the files, checked moves the folder to the system Trash after the app validates it; disabled for the current project with the hint `app.project_is_open`). The prototype's "All statuses" filter is implemented as "All / Current project".

**A4 / A8 New project**: a dialog: project folder (readonly path + "Choose folder…"), the hint "Project files and assets will be saved in this folder.", and an optional multiline initial instruction. After choosing a folder it calls `check_project_directory`: when the folder does not exist or is not writable, an error is shown under the field and creation is disabled; when it is non-empty and an initial instruction exists, the A8 warning "This folder already has content…" is shown and the primary button becomes "Remove instruction and open" (clear the instruction then `create_project`, opening it as an existing project); when it is non-empty and there is no instruction, the primary button is "Open project". When `create_project` fails, the dialog stays open and shows the error.

**A5 Welcome / A6 Empty state**: title, description, "New project…" and "Open project…". A5 offers language selection in the top right (`ui.language`), and when no text model is configured it offers a "Configure text model" button; the `helloCompleted` key is retained for compatibility on first entry or after completing onboarding.

**Previz (`Route::Previz`)**: previz description input, aspect ratio (16:9 / 9:16 / 2.39:1 / 1.85:1 / 4:3), duration (auto / 5 / 10 / 15 seconds), pasted reference images (at most 4 PNG/JPEG/WebP/GIF, each ≤ 10 MB, 20 MB total), 3 example descriptions, the "My previz scenes" list (new scene, rename, remove); generation requires an empty folder (`白模预演.json`, previz.json). Until [previz](previz.md) is integrated, the entry and an empty-state explanation are kept.

**Project card data**: the name and path come from `ProjectSummary`; the cover, canvas count and last opened time come from `project_overview` (read-only, with a capped scan, results cached in-process by directory and last opened time); covers load lazily per visible area, and a placeholder block generated from the first character of the project name is shown when missing.

### Asset library (C4–C9)

The global asset library root is `<data directory>/assets`, with listing and operations provided by [app global asset library](app.md#global-asset-library).

- Toolbar: "New folder…", "Import assets…" (`Dialogs::select_file` multi-select → `import_assets`, single file ≤ 100 MB, the task enters the queue).
- Left column folder tree (the default expansion follows `general.assetFoldersExpanded`); middle column search, type filter (all / images / videos / audio / documents / 3D / other, with counts for each), sort (last modified / name / size), breadcrumb and "n items", grid (`Asset/GridItem`: thumbnail, name, "format · dimensions or duration or size"); in multi-select mode grid items show an ordinal badge and the bottom bar shows "n items selected / Cancel / OK"; right column details: preview, "Preview…", "Add to canvas", type, dimensions, size, source, location; the bottom hint "Drag assets into an open canvas".
- The grid is virtualized; thumbnails decode in the background to the cell size and are cached; while scrolling, thumbnails are requested only for visible items and one screen before and after, and decoding tasks not yet started are cancelled as soon as they leave the viewport.
- Context menu: preview, add to canvas, move to…, reveal in Finder, rename, delete (the confirmation states the name and "permanently delete", and for folders that it includes all content). The "Save to asset library" dialog offers a file name, an output choice (when a node has multiple outputs) and the destination folder tree, and submission calls `save_selection_to_assets`.
- **C5 Image viewer**: full-screen overlay, "1 / n", close, previous / next (← →), zoom (−, percentage, ＋, fit), drag to pan, wheel to zoom, Escape to close.
- **C6 Video viewer**: play / pause (Space), time "00:00 / 00:08", progress bar drag, rewind/forward (← / → ±5 seconds), volume (↑ / ↓), speed, full screen; the picture and decoding come from [media](media.md#playback), and before `media` is integrated it shows "Cannot preview this video" and offers "Reveal in Finder".
- **C7 Drag into canvas**: when dragging from the asset library or the left sidebar assets onto the canvas, the canvas shows a drop placeholder card "Release to create an image node" (showing an image / video / audio / text node per file type); releasing calls `add_asset_to_canvas(canvas, vec![asset], world coordinates)`; dragging out of the canvas or Escape cancels. Dragging in system files (`GraphEvent::Drop { position, payload: DropPayload::Files(files) }`) calls `import_files_to_canvas`, offsetting multiple files by 32 px and reporting an error for unsupported types.
- **C9 Added**: the new node flashes its selection outline once and a notification "Added to canvas" with "Undo" appears.

### Canvas

The base variant tab is always pinned first in the entity Inspector, its content is editable, and deletion and ID rename are disabled. A video reference chip uses the source name plus 「首帧」 (first frame) or 「尾帧」 (last frame); completion places these two before the other frame selectors. Semantic projects use [entity library, Inspector and canvas interaction](project-model.md#user-experience-and-interaction-flows) and [SCREENS](../../design/SCREENS.md#canvas-the-canvas-area-in-workspace). Generation, reference and asset nodes switch to `ref` or `media`, and the canvas persists view data locally only. The legacy node forms and action tables are kept only as a reference for the retained tool behavior.

`CanvasPanel` is the controlled host of `node-graph`. Open canvases keep their task running state in the background; switching tabs does not interrupt in-flight generation.

**Empty states and hints**: with no open canvas it shows "Open or create a canvas from the left to start creating"; when the canvas is empty it shows "Double-click the canvas to add nodes" and quick generation buttons (image generation, video generation, audio generation, Previz, created at the viewport center); when the canvas has nodes but none in the current viewport, a dismissible hint "No nodes in the current view" with "Return to nodes" (calling `GraphController::fit`) floats up.

**Data**: on open or resubscribe it takes `canvas_view` and the semantic snapshot, and `CanvasProjection` produces `GraphData` and a `NodeViewModel` per node (see [Performance design](#performance-design)). `GraphEvent` → `CanvasCommand`:

| `GraphEvent` | Handling |
|---|---|
| `NodesMoved` | One `MoveNodes` plus a `BringNodesToFront` that saves the moved cards' new stacking order in the same transaction, at the end of their siblings under the same parent; when entering or leaving a group (assigned to the smallest deepest intersecting group), one `FinishGroupDrag`; dragging while holding `Alt` copies, and dragging while holding `⌥⌘` (Windows `Ctrl+Alt`) copies the same mounts so their projected dependency lines follow, with `DuplicateNodes` + `FinishGroupDrag` in the same batch as one undo step |
| `NodeResized` | `ResizeNodes` (groups at least 120×80) |
| `NodeMeasured` | Writes the measured size into the projection (not into history, not saved) |
| `Connected` | Project transaction on the generation node's `<inputs>`; the `validate_connection` callback pre-checks by port type (rejects self-connections and checks `*` / arrays / node custom rules such as audio generation forbidding referencing both images and audio), and invalid connections show no snapping |
| `ConnectionDropped` | Opens the add node popover at the drop point (B2), listing only compatible types, and creates a node and connects the first valid port after selection; a hint is shown when there is no compatible port |
| `EdgeRemoveRequested` | Project transaction removing the semantic input that produced the projected dependency line |
| `SelectionChanged` | Updates the selection (host state), raises the newly selected cards for the session without writing the canvas, and refreshes the selection toolbar and the related edge highlighting |
| `ViewportChanged` | Stores the viewport; commits one `SetViewport` 300 ms after the gesture ends |
| `NodeActivated` | Opens the node's edit state (a text node enters body editing, a media node opens the viewer) |
| `NodeHovered(Option<NodeId>)` | Updates the host hovered node, computes the related edge set in O(degree) through `ReferenceIndex` and passes it to `EdgePresentation` (without rebuilding `GraphData`) |
| `CanvasDoubleClicked { position }` | Opens the add node popover (B2) at the world coordinate `position` |
| `EdgeActivated` | Selects the edge and shows a "Disconnect" button at its midpoint |
| `ContextMenu` | The context menus of the canvas (upload, add node, undo, redo, paste), the selection (save to asset library, create copy, arrange horizontally / vertically / in a grid, delete selected nodes), nodes (save to asset library, rename, copy node, create copy, only this node, run from here, delete node) and groups respectively |
| `Drop { position, payload: DropPayload::Files(files) }` | See C7 |

**Toolbar and canvas controls**: the top-left toolbar: "+ Node" (B2), select (V) / hand (H) / marquee, search nodes (⌘F / command palette `#` mode), auto arrange (`arrange_canvas`, arranging the selection when there is one and the whole graph otherwise; a one-time "Undo arrange" hint appears afterwards), grid snapping (16 px), show / hide edges, show / hide minimap, help menu (the tutorial and feedback are external `Link`s). The bottom-left zoom controls: −, percentage (wheel fine adjustment of 1% and click-to-type 20%–800%), ＋, fit (`GraphController::fit` then commit `SetViewport`). The bottom-right `MiniMap` supports drag-to-pan, wheel zoom and click-to-center.

**Selection toolbar and selection connection handles**: when one node, multiple nodes or a group is selected, a selection toolbar floats above the selection bounds: the selection count; for a single runnable node it shows "Only this node" and "Run from here"; for a selected group it offers a group background color popover (11 swatches + custom opacity, default 25%); for multiple selections it offers horizontal / vertical / grid arrangement (80 px spacing), create copy (names suffixed with " - copy"), group (`canvas.group.default_name`), merge groups, ungroup, save to asset library, delete. To the right of a multi-selection or group, **selection connection handles** are drawn; dragging them onto a target node or port traces all matching source ports, draws valid and invalid preview paths and highlights matching ports, and automatically pans when dragged within 40 px of the canvas edge; dropping on empty space opens the add node popover listing only types that accept all source types.

**B2 Add node**: triggered by the toolbar "+ Node", double-clicking empty space, the canvas context menu, Tab (at the pointer) or dragging a port/selection handle to empty space. A search box "Search nodes…" at the top; below it, built-in and plugin nodes are listed in the tree order and up to 3 levels of groups configured by `general.nodeMenu` (aliases and hiding supported; without configuration the default order is text/image/video/audio then alphabetical, frame analysis is hidden by default, and "Upload" is appended at the bottom), each item with an icon, name and type label (Text, LLM, Image, Video, Audio, Scene); ↑↓ to select, → to expand a submenu, ← / Esc to go back or close, ↵ to insert.

**Node cards and reference highlighting** (corresponding to prototype B1 nodes): a top status dot, icon, title (`data.label`, falling back to the legacy top-level `label`, renamed by double-click or F2), resolution/summary metadata, type label and action buttons (refresh / remove / more); a body summary; bottom "input / output" port rows. When selected the outline uses `border/focus`; when a node is hovered (`GraphEvent::NodeHovered`) or selected, the related edge set is computed in O(degree) through `ReferenceIndex` and passed in via `NodeGraph::edge_presentation(EdgePresentation::new().with_visible(...).with_active_color(...).with_highlighted_edges(...).with_animated(...).with_reduced_motion(...))` (without triggering `GraphData::replace`): related edges and ports stay highlighted (visible even when "show edges" is off) and other edges are dimmed; the active edge color follows `general.canvasEdgeColorMode` (`none` / `theme` / `custom` + `general.canvasEdgeColor`), flow animation is controlled by `with_animated` with `general.canvasEdgeAnimationEnabled`, and pauses automatically while the viewport moves or when reduced motion is on (`with_reduced_motion(true)`).

**Run state, quotes and cost confirmation**:
- The node card status dot and label follow `NodeRunState`: waiting (neutral), running (accent color, the dot breathes slowly, animated only while running), generating n/m (with progress), result pending review (warning color, B3), failed (error color, the notification includes "Error details" and an "AI explanation" entry that calls a text model, plus "Retry"), completed (shown briefly, then back to default).
- **B3 Result pending review**: the node label reads "Result pending review" and the body "Whether the provider received the request is not yet confirmed."; the corresponding tool card in the AI assistant shows "The request may have been submitted. Check the provider's task status first." with "Check task status" (`resume_generation`); when an open canvas has a `data.mediaTask` pending recovery, the node send button shows "Review task" and checks and recovers automatically. The status bar shows "n tasks pending review".
- **Run entries**: title bar "Run" = `run_canvas(All)`; the selection toolbar and node context menu "Only this node" = `run_canvas(Node)`, "Run from here" = `run_canvas(Downstream)`; while running, "Run" becomes "Stop" (cancels that run task).
- **Quotes and cost reminders**: media generation nodes show an estimated price label at the bottom (calling `quote_generation`: "Estimating…" / the price / "Cannot calculate price"), and sending is disabled while cost reminders are on and the estimate is loading. When `ApprovalRequest::GenerationCost` arrives, the "{provider} cost reminder" dialog opens: showing the estimated cost, "Remind me when a single quote exceeds {threshold}" with inline "Edit" of the threshold (≥ 0, saved via `MediaProviderChange::SetCostReminder`), the checkbox "Do not remind me again for this provider", "Cancel" and "Continue generating"; confirmation requests are handled one at a time in order, and batch tasks are confirmed once by the total amount.

**Keyboard and clipboard**: `node-graph` does not hold focus; `CanvasPanel` holds a `FocusHandle` with `.tab_stop(true)` and handles the following per `general.canvasShortcuts`: Delete / Backspace deletes the selected nodes, Tab adds a node, V / H switch move and hand, ⌘F node search, ⌘A select all, ⌘C / ⌘X / ⌘V, ⌘D create copy, ⌘Z / ⇧⌘Z undo and redo, ⌘G / ⌥⌘G / ⇧⌘G group / merge groups / ungroup, Alt+Shift+F arrange canvas, holding Space for a temporary hand, arrow keys nudge 1 px (⇧ 10 px, committed once on release), ⌘0 fit, ⌘= / ⌘- zoom, Escape cancels the current drag or clears the selection, F2 renames a node. Clipboard: with a single node with an image output selected, ⌘C copies the bitmap to the system clipboard and hints "Image copied"; other selections call `copy_canvas_nodes` / `paste_canvas_nodes` (pasted at the pointer or the viewport center; a cross-project paste containing file references is rejected); when the system clipboard does not hold tokens, image / video / audio files or plain text (stored as a `粘贴文本.txt`, pasted text.txt, text node) automatically create the corresponding node.

#### Built-in nodes

Each node type has one view module providing the Full view, the Simplified view, the floating action bar and bottom parameter panel when selected, context menu items and acceptable file types. The prompt editor of every generation node supports `{{ref N}}` reference chips, dragging or `Alt+←/→` to adjust the `data.referenceOrder` order, and typing `@` to open a three-level menu (reference references / asset references / global asset library); image generation and video generation nodes offer a "History" dialog (20 items per page, marking the "current result" and supporting "Set as current result"). Type strings and data fields follow [canvas](canvas.md#document-model) and `master:packages/nodes/*`.

| Node | Ports | Body and empty state | Core parameters and operations | Dependencies |
|---|---|---|---|---|
| Text (`text`) | In `[VIDEO, IMAGE, STRING, FILE]`; out `STRING` | Markdown summary (first 200 characters, laid out as plain text without Markdown parsing) or subtitle plain text | Activate to edit the body with `RichTextEditor` (supporting a switch to source), stored at `assets/<id>/content.md`; bottom reference card, prompt, text model selection and streaming generation (no cost dialog); on read failure, copy the body and re-read from disk | [app canvas run orchestration](app.md#canvas-run-orchestration) |
| Image (`image`) | In `IMAGE`; out `IMAGE` | Thumbnail (decoded to the card size) and resolution; empty state "Upload", "Choose from asset library" | Activation opens C5; compare with the original, paint to redraw (annotations generate child nodes), adjust lighting, change viewpoint, panorama, grid split, marker brush, replace image, and more retouching / cutout tools | — |
| Image generation (`imageGeneration`) | In `[IMAGE, STRING]`; out `IMAGE` | Prompt summary, model name, candidate thumbnail strip, generation history; placeholder icon in the empty state | Image toolbar + history (20 per page); bottom reference card, expandable prompt, model selection remembered per media type, settings (aspect ratio / resolution / count / model rule form), price label, generate / stop / review task | `generate`, [app canvas run orchestration](app.md#canvas-run-orchestration) |
| Video (`video`) | Out `VIDEO` | First-frame thumbnail and duration, hover preview; empty state "Upload", "Choose from asset library"; export progress ring | Activation opens C6; retake a clip, extract audio, separate audio and video, trim a clip, analyze frame by frame, capture video frames (current / first / last frame), replace video, and more editing / color grading / subtitle tools | [media](media.md) |
| Video generation (`videoGeneration`) | In `[IMAGE, VIDEO, AUDIO, STRING]`; out `VIDEO` | Player and generation progress | Video toolbar + history; 6 generation modes (text to video / single image reference / first and last frames required / last frame optional / first frame optional / mixed reference, switched automatically by connected references) and the `retake` clip retake track (at most 5 segments, each 4–30 seconds), duration, resolution, aspect ratio, generate audio switch, price label, generate / stop / review task | [media](media.md), [app canvas run orchestration](app.md#canvas-run-orchestration) |
| Audio (`audio`) | Out `AUDIO` | Waveform thumbnail or file name and duration; empty state "Upload", "Choose from asset library" | Waveform playback, speech to text (generating a text node), trim audio, adjust speed, replace audio | [media](media.md) |
| Audio generation (`audioGeneration`) | In `[IMAGE, AUDIO, STRING]`; out `AUDIO` | Waveform player (connection validation: image and audio references are mutually exclusive and at most 1 in total, text unlimited) | Language (Chinese / English), sample rate (8k–48k), output format (wav / mp3 / pcm / ogg_opus), price label, generate / stop / review task | [media](media.md), [app canvas run orchestration](app.md#canvas-run-orchestration) |
| Frame analysis (`frameAnalysis`) | In `VIDEO` | Player or "Waiting for upstream video", progress, "n shots" and a keyframe thumbnail strip | Checkboxes to export keyframes / video clips / the original audio track (generating `S01`/`M01`/`A01` in groups of 12), detection parameters, the AI assistance switch (focus hint ≤ 2000 characters and the model), start / re-analyze, view report | [media](media.md) |
| Previz (`trumanMap`) | In `STRING`; no output | Scene thumbnail frame and "Open scene editor" | Opens the full-screen 3D scene editor and exports image / video / text nodes to the canvas or a packaged download | [scene](scene.md), [previz](previz.md) |
| Group (`group`) | None (container) | Title bar (double-click to rename, default "Group") and a translucent background color | Background color swatches, ungroup, merge groups, resize from the four corners (at least 120×80) | — |
| Plugin nodes | Declared by the plugin | Plugin `UiTree` | Driven by plugin events | [plugins](plugins.md) |

Nodes that depend on `media`, `scene` or `plugins` are shown with the Simplified view plus a "This node needs X" hint until the corresponding module is integrated, with data preserved as-is.

### Documents

The file tree, canvas list and editor tabs show [object display names](project-model.md#object-identity-and-display-name), and file operations use real ID paths. An ordinary rename changes the display field, and the Inspector offers a separate ID rename action. The editor handles chips, search and source switching per [reference source and interface presentation](project-model.md#reference-source-and-interface-presentation).

Semantic Markdown source and rich text keep the same source revision and support chips, jumps, diagnostics and quick fixes. Version history restore and document changes enter the same project undo.

`DocumentPanel` opens text files in the project ([app document session](app.md#document-sessions)). Header: the "Rich text / Source / Preview" segmented control and "Save". Canvas `.json` files cannot be opened as ordinary text and must be expanded in the file tree or opened as a canvas.

- **Rich text (C1, C10)**: `RichTextEditor::open`; toolbar: paragraph style (body, heading 1–3), bold, italic, lists, links, insert asset…; on `EditError::UnsupportedStructure` it switches to source automatically and shows a one-time hint.
- **Source (C2, C11)**: GPUI Kit `Editor`, with line numbers, Markdown syntax highlighting (`syntect`), a line wrap switch, find and replace (⌘F), and an encoding label (showing `DocumentView::encoding`: UTF-8 / UTF-8 BOM / UTF-16 LE / UTF-16 BE).
- **Preview**: `TextViewState::markdown`, with images and links going through host policies (`TextView::image_source`, `TextView::on_link_click`): workspace images through `project_file_source`, remote images and rejected paths showing a placeholder; links go to `open_url`.
- **Saving and encoding**: the three views share one edit buffer and disk revision number; switching views does not save. `app` supports the four encodings UTF-8, UTF-8 BOM, UTF-16 LE and UTF-16 BE as-is and keeps the original encoding when writing back; opening files over 20 MiB, binaries containing `\0` or unsupported encodings is rejected (`app.unsupported_text_encoding`) without modifying the original file. When unsaved, the tab shows a dot and the status bar shows "Unsaved changes"; ⌘S saves manually, auto-save runs 400 ms after editing stops (preference `ui.document.autosave`, on by default), and the document is flushed and saved before leaving the document view; when the window gains focus or a tab becomes visible again, unmodified tabs are re-checked against the disk version (at most 2 concurrent reads).
- **C3 Save conflict**: the dialog "'file name' was modified elsewhere" with "Cancel / Reload / Save a copy… / Overwrite…"; reloading discards the buffer after confirmation (`Reload` of `save_document`); saving a copy chooses a new relative path in the project (without overwriting an existing name); overwriting goes to the C8 second confirmation "Overwrite the disk version of 'file name'?" → `Overwrite`.
- **C11 Disk version loaded**: when an external modification occurs and the buffer is unmodified, it loads automatically and shows the notification "Disk version loaded"; when the buffer is modified it shows the inline banner "The file on disk was modified" with "Reload from disk".
- **Open methods and file extensions**: the extension mapping reads the settings key `documentExtensions` (including `"canvasNode"`); a single candidate or a configured default opens directly, and multiple candidates raise the "Choose an open method" dialog (a radio list showing the extension and version, with "Set as default for this file type" checked by default); with no available extension it prompts to enable one in plugins. When an extension is disabled, unmodified tabs are closed, while tabs with unsaved edits are kept and show an error banner.
- **Project full-text search and replace (⌘⇧F)**: the sidebar or a panel view calls [app project full-text search and replace](app.md#project-full-text-search-and-replace). Literal matching and a case-sensitivity option; skips binaries, canvas JSON, files over 2 MiB and unsupported encodings; limits of 1000 files, 1000 folders, 20 MiB of text and 500 matches; cancellable at any time, showing partial results found so far and the reasons for the first 5 read errors. Results are grouped by file with checkboxes, "line:column" and context snippets; clicking a match opens the file and locates it directly. Replacement first previews −/+ differences in a `Diff` (files over the limit are marked as not taking part), and after confirmation replaces file by file against the expected text and content revision, stoppable at any time without rolling back completed files.
- **Outline**: headings are extracted from the buffer and recomputed in the background 300 ms after editing stops.

### AI assistant

The input box and the chat transcript share [reference source and interface presentation](project-model.md#reference-source-and-interface-presentation). The input stores IDs; a valid ID in the output presents its name through a snapshot, and an invalid reference keeps the source and gives a diagnostic.

The right column `AgentPanel`; each project can open multiple sessions and keeps the active session receiving streaming output when switched away.

**Header**: session name (double-click or Enter to rename inline, 1–80 characters, IME-safe; a new session is automatically named after the first 80 characters of the first prompt when first sent), a "Long thinking" tag (shown when the reasoning tier is high or above), a subagent popover button (listing sub-session states and task summaries; clicking switches into the sub-session and shows "Return to parent Agent"), a node tool control button (a dialog reading and writing `agentNodeTools`: three switches for image/video/audio generation + advanced settings with at most 100 tool names per category, with the `node:` prefix removed automatically), and a ⋯ menu: new conversation, branch the current session (with a hint to wait for saving when there are unsaved messages), compact context (`/compact`, disabled while running), conversation history, automation, reveal the session file in Finder.

**Panel vertical stack (top to bottom)**: message list (`MessageScroller`) → compaction status bar ("Compacting context…") → **goal bar** (when incomplete, shows the state "in progress / blocked / paused / awaiting resume" and "rounds started / round limit", with actions: inline edit ≤ 8000 characters, pause / resume, clear) → **automation status bar** (showing the most urgent running / queued / upcoming tasks, a relative countdown, "+n items" and a cancel button) → **queue panel** (follow-up messages already queued while running; each can be steered immediately, edited back into the input or deleted; editing requires an empty input box) → **plan review card** (replaces the input box while awaiting an `exit_plan_mode` question: the Markdown plan body and three buttons "Discuss", "Continue planning", "Approve and run") → input box.

**Transcript** (`TranscriptModel`, see [Performance design](#performance-design)):

| Row | Content | Interaction |
|---|---|---|
| Empty-state welcome card | A welcome message and 3 suggested prompts | Clicking fills the input box (does not send immediately) |
| User message | Bubble (`Bubble`), steering/automation tag, attachment chips, `@` reference chips (click to preview, text truncated to 12000 characters) | Hover or focus shows: copy (mentions serialized as `@canvas / label`), edit and resend (saves a draft, `AgentCommand::Resend` replaces subsequent records after service confirmation), create a branch from this message, delete (disabled while running and for reported or proxied messages) |
| Assistant text segment | Markdown (`TextView`), fading in while streaming; safe link policy and a 512-image size cache; links and images stay lazy during streaming | Select to copy; links go through the host `open_url` |
| Thinking card | Auto-expands while streaming with a live timer ("Thinking · 12.3 seconds") + a shimmer on the last 3 lines; when thinking ends or body/tools start it collapses automatically to "Thought for 12.3 seconds" + "Expand" | Expanding builds the full virtualized rows on demand |
| Tool call card (`Agent/ToolCall`) | A dedicated card (canvas tools show node location chips; browser tools collapse into one browser panel per turn; the question tool renders the question card) + a raw parameter/result view collapsed by default (highlighted JSON up to 16 KB, plain-text scrolling with copy above 16 KB) | Expand parameters and results; canvas tool results offer "Locate node" |
| Command card | Command, working directory, whether it runs without the sandbox (prominently flagged), the last 200 lines of output | "View all output" opens a side drawer panel (virtual list) |
| Approval card (`Agent/PatchApproval`) | "Approval needed · modify n files" / command approval, pending tags, a per-file `Diff` view of the patch | Reject, abort, approve (`answer_approval`); becomes inactive after an answer and is removed when the request settles or is invalidated |
| Question card | Title, question, state tag (waiting for your answer / answered / skipped / preparing / finished); supports single choice, multiple choice, dropdown, number, switch, multiline/single-line input (≤ 8000 characters) or options + free-form input | Required-field validation, "Submit answer" (`answer_question`), "Skip"; after answering, shows "field: value" |
| Plan checklist (`Agent/Todo`) | "Plan · completed / total", each step `pending` / `in_progress` / `completed` | Read-only |
| Subagent card | Sub-session name, state (preparing / running / completed / failed / limit reached / cancelled / awaiting input / state to be confirmed), result summary | Clicking enters the sub-session transcript |
| Status row | Retrying, compacting, stopped ("Generation stopped"), error (`error.<code>`) | Error rows carry "Retry" |

Approvals and questions follow `AppSnapshot::pending_approvals` / `pending_questions`: the `ApprovalChanged` and `QuestionChanged` events carry only IDs, and the interface fetches the current content with `pending_approval(id)` / `pending_question(id)`, treating a miss as finished. When awaiting confirmation or after a reply completes while the window is unfocused, a notification is sent (controlled by `general.agentNotificationsEnabled`). Approval has only approve, reject and abort; there is no "Allow for this session" or "Allow all".

**Input box**: a drag handle at the top adjusts the height (44 px to half the screen, ↑/↓ keys step by 16 px); the placeholder reads "Keep going… @ to reference nodes or files, / to invoke skills";
- **`@` mention menu**: calls `mention_candidates` with the reference sources (semantic objects of the current project) and the global asset library, with breadcrumbs, a 180 ms debounced search, a virtualized list and "Load more" pagination; nodes with multiple outputs support multi-select then "Insert references"; after confirmation, `resolve_mention` produces `AgentMention` chips, at most 20 mentions per message.
- **`/` command and skill menu**: typing `/` (also accepting the full-width `／` and `、` with automatic normalization) opens built-in commands (`/plan [off|text]`, `/goal [text|pause|resume|clear|edit]`, `/compact [note]`, `/automations`, `/timer`) and project skills (`/skill:<name>`), hiding unavailable items while running; pure commands support text only.
- **Attachments**: select, paste or drag in (the overlay reads "Release to add attachments"), images / videos / readable documents up to 100 MB each, text up to 400 KB, at most 20; pasted text over 2000 characters or 30 lines automatically becomes `粘贴文本.txt` (pasted text.txt, ≤ 100000 characters) and can be "restored to the input box"; attachments and mentions cannot be added while running.
- **Send and queue**: when idle, Enter sends and ⇧Enter inserts a newline (during IME composition, Enter, Escape and arrow keys go to the input method); while running, "Send" becomes "Stop", Enter adds a pure-text message to the follow-up queue, and ⌘Enter steers the current task immediately.
- **Bottom bar**: model and reasoning tier popover (grouped by provider, searchable; switching models resets incompatible reasoning tiers, and tiers include the default and the model-supported `off`–`max`); a context usage ring indicator (warning at 75%, danger at 90%) with the text "Context 42% · 54k/128k" (hovering shows input/output, cache hit rate and tokens/s details).

**Conversation history**: a side drawer panel; `list_agent_sessions` grouped by modification time (today, yesterday, earlier), each item with name, message count and a running marker; session files from `master` and the old `.agent/sessions` directory are outside project session loading, while a damaged or unsupported supported file shows "Read only" and the `agent.session_invalid` text when opened; search filters by name; row menu: open, rename, branch, delete (`delete_agent_session`, the confirmation states the session name; when only one session remains, delete is hidden or disabled with a fallback handling of `app.last_session`).

**Automation**: a side drawer panel with three views (list / create and edit / run records), calling `automations()` / `update_automation`. The list is sorted by running, queued, unread and next run, and supports run now, edit, pause/resume, cancel and delete (with confirmation); clicking a run result locates and highlights the corresponding session reply. Editing validates the name (≤ 120), content (≤ 8000), frequency (once only in the future / fixed interval ≥ 5 minutes / daily / weekly), time zone, run location (new / current / original conversation) and model.

### Settings sections

The fields, settings keys and legacy behavior of each section follow `master:apps/web/src/components/settings/panels/**` and `master:apps/web/src/stores/settings.ts`; section pages follow the layouts of prototype D: section title, group title, left label with right control or a full-width table, and a details column on the right. Changes take effect immediately and are saved with the settings revision; a revision conflict (`app.conflict`) shows "Settings were updated; reload before saving" and allows reloading.

- **Text models (D1–D3, D10–D12, D14–D16, D24, D27, D33, D37)**: the top shows "n models", provider switch chips, "Edit provider…" and "Add provider…"; the model table (model, provider, context, max output, reasoning); the details column (model ID, provider, context window, max output, reasoning tiers, "Edit model…"). Edit provider dialog: Provider ID (starts with a letter or digit, may contain `._-`, case-insensitively unique), display name, protocol (`openai-completions` / `openai-responses` / `anthropic-messages`), Base URL (HTTP(S) only, without credentials/query/fragment), API key (password field, revealable, left blank to keep the stored value or for a local unauthenticated service), custom request headers (names are HTTP tokens and unique, values are Latin-1 without control characters), "Fetch model list" (`discover_text_models`; the button becomes in progress and can be cancelled; failure shows the D10 error text and "Retry fetch"; success shows "Found n available models" in a virtual table supporting search and multi-select "Add checked models (n)"); deleting a provider is supported (second confirmation "Delete provider 'X' and all its models?"). Edit model dialog: model ID (read-only when editing, required and unique when added manually), display name, context window (positive integer), max output (positive integer), thinking intensity tiers (inherit the model catalog / disabled / custom `off`–`max` interface values, only `off` may be left blank). A successful save shows "Model settings saved" (D16). Reading and writing go through `text_provider_settings` / `apply_text_provider_settings`.
- **Media models (D13, D17–D23, D25, D26, D28–D32, D35, D36)**: provider chips (all + each provider), type chips (all / images / videos / audio), "n models", the model table (model, provider, type, state available / to be configured), the details column (model ID, provider, media type, supported inputs, connection state, provider balance with a "Refresh" button through `media_balance`, "Cost reminder…", "Configure provider…"). Configure media provider dialog: required provider configuration items, the API key and the note "The application will use this key to connect to X."; after saving it shows "Provider settings saved" and refreshes the state. The cost reminder dialog configures `mediaCostReminders.<providerId>` (enable switch, reminder value ≥ 0, enabled by default / 30, via `MediaProviderChange::SetCostReminder`). Below it is a read-only list of legacy `.ts` providers (file name, provider ID, SHA-256, configuration keys) with a delete entry (requiring the full file name for confirmation, via `MediaProviderChange::RemoveLegacy`).
- **Appearance (D4)**: appearance mode (system / light / dark, `ToggleGroup`, reading and writing `ui.theme`), visual style (Precision / Tactile, `ui.theme_style`), palette (Graphite / Paper / Tide, `ui.theme_palette`), accent override (optional, 6 preset swatches + a custom hex value, `ui.primaryColor`), startup animation switch (`ui.startupAnimation`, effective on the next launch), interface scale (85%–125%, in 5% steps, default 100, `ui.fontScale`, changing the rem base), "Restore interface defaults" (keeping language and the startup animation), and a "Live preview" on the right (a scaled-down workspace preview that changes immediately with the selection).
- **Connectors (D5, D9)**: the MCP server table (name, type stdio / Streamable HTTP / SSE, state running / stopped / connection failed), "View connection details…" after selecting a row (tool list, recent errors, authorization state), the "Add connector…" dialog (quick create: name ≤ 100, transport, launch command and arguments or service URL, working directory, environment variables / request headers; import from JSON ≤ 1 MB; import `.dxt`/`.mcpb` ≤ 50 MB; "Test connection", cancel, add; hint "Takes effect in the next Agent turn after saving"); the A2A team list (name, address, online tag, "Disconnect") and "Connect team…". Operations go through `connector_settings`, `apply_connector_settings` and `start_connector_operation`; the connector authorization approval card states that authorization does not cover changes to the content of external executables.
- **Logs and diagnostics (D6–D8)**: time range (last 15 minutes / 30 minutes / 1 hour / 24 hours / 7 days), level (all / error / warning / info / debug), search; a table (time, level, source, event) with `DataTable` virtualization reading `LogHandle` queries in pages; expanding a row shows structured fields. The "Export diagnostic bundle…" dialog (scope, time range, the note "The diagnostic bundle will be saved in the exports folder of the Openflow log directory.") → export task (cancellable); the completion dialog shows the file name with "Done" and "Reveal in Finder". When logging is unavailable (`app.logging_unavailable`) the section shows an empty state and the reason.
- **General**: language (`ui.language`, default `system`, effective immediately); Agent notification switch (`general.agentNotificationsEnabled`, on by default); asset library folders expanded by default (`general.assetFoldersExpanded`, off by default); canvas edge animation switch (`general.canvasEdgeAnimationEnabled`, on by default); canvas edge highlight color (`general.canvasEdgeColorMode`: `none` / `theme` / `custom`, writing `general.canvasEdgeColor` when custom); canvas shortcuts (`general.canvasShortcuts.<action>`, supporting "key recording" and "manual entry" modes, restore defaults, conflict validation within the same gesture type, modifier keys only for drag/additive selection, and a read-only touchpad/mouse gesture note row); node menu editing (`general.nodeMenu`, up to 3 cascading levels, supporting drag reordering and moving in and out of groups, hide switches, aliases ≤ 40 characters, new groups, removing groups while keeping children, restore defaults); the default open method dialog (`documentExtensions` table, which can be cleared to restore "choose automatically / ask every time", with uninstalled extensions marked "(unavailable)").
- **Personalization**: managed through [app personalization documents and local memory](app.md#personalization-documents-and-local-memory): the Openflow instructions (`PersonalizationDocument::Agents`, `AGENTS.md`, multiline edit ≤ 20000 characters, showing the character count and unsaved state, "Reload" with a discard confirmation, "Save" with `PersonalizationRevision` validation, and a conflict returning `app.conflict` while keeping the current draft and showing a hint); the local memory switch (`personalization.memoryEnabled`, on by default); the "View / edit local memory" dialog (`PersonalizationDocument::Memory`, `memories/memory.md`, a Markdown view with edit and save, showing "No local memory yet" when empty); "Delete local memory" (`delete_local_memory`, with the confirmation stating "All local memory shared by all workspaces will be deleted. This cannot be undone. The Openflow instructions are kept.").
- **Plugins**: three tabs: installed (search, install a plugin file ≤ 20 MB, type filter with counts: all / nodes / file extensions / skills / tools, "Hide built-in plugins" checkbox, enable/disable, configuration dialog, export for sharing, clicking to view the skill file tree or README, uninstall confirmation); FFmpeg (`ffmpeg.mode` / `ffmpeg.source`, state tags, re-detect, download source and install/cancel, advanced paths); local models (ONNX Runtime / whisper.cpp state, missing dependency hints, download source, import file, delete confirmation). Operations of plugins and local models are integrated together with the corresponding module's `app` assembly; before that the tabs show a "Not available yet" explanation.
- **Developer**: a confirmation overlay on first entry (state stored in `ui.developer_unlocked`); the Agent system prompt (`agentSystemPrompt`, stored as an empty string when blank or default, validated to keep the `{{tools}}`, `{{guidelines}}` and `{{environment}}` placeholders, with "Restore defaults"); the log level; "Open data directory" and "Open log directory" (through `FileManager::reveal`); reset the first-welcome state (`helloCompleted`); manually install a local plugin (with a force overwrite option).
- **About**: the Openflow logo, version number, the Desktop tag, the "GitHub repository" external `Link`, the Apache-2.0 License, check for updates (per installation channel, with `.deb` showing a system package manager hint), the current data directory and "Reveal in Finder".

### State and data flow

```
AppHandle ──subscribe──▶ EventPump（background task）──▶ AppState（foreground entity）
                                               │ merged and dispatched per frame
                    ┌──────────────┬───────────┼──────────────┬─────────────┐
                    ▼              ▼           ▼              ▼             ▼
               ProjectState   CanvasPanel  DocumentPanel  AgentPanel    TaskCenter
```

- `AppState` holds `AppHandle`, the latest `AppSnapshot` and the subscription. `EventPump` awaits `AppEvents::next` in the background, puts events into a queue and requests one foreground refresh; the foreground takes all events at once on the next frame, merges them by object (multiple `CanvasChanged` for the same canvas merge into one projection update, and only the latest `TaskSnapshot` is kept for the same task), then dispatches to the entities. Each entity calls `cx.notify()` only when its own state changes.
- `SemanticSnapshotChanged`, `ProjectEditConflict`, `ProjectHistoryChanged`, `RepositoryChanged` and `ProjectTrashChanged` update the affected canvas, document or history view; when an event carries a version the panel cannot apply incrementally, the panel re-reads the project snapshot and diagnostics from `AppHandle`.
- On `ResyncRequired`, panel reopening and project switching it subscribes again, replacing the state with the new snapshot; open canvases re-fetch `canvas_view` and the semantic snapshot and go through the full projection, and open sessions call `subscribe_agent_session` again. The same applies to an agent session's `SessionDelivery::ResyncRequired`.
- A user operation → `cx.spawn` calls `AppHandle` → the result returns to the foreground to update the entity. Errors go to `ErrorCenter`. All asynchronous buttons show an in-progress state within 100 ms and prevent repeated submission meanwhile.
- During a drag only the internal preview in `node-graph` is updated; one command is committed on release; after commit the projection follows `CanvasChanged`.
- Interface preferences are read from `settings()` by the `UiPreferences` entity; writes are merged for 500 ms and then submitted with `update_settings` and the revision, and on `app.conflict` the settings are re-read and unsaved changes are replayed.

**State retention**:

| State | Retention scope | Location |
|---|---|---|
| Open tabs, center mode, left and right column widths and collapsed state, split ratio | Across restarts, per project | Settings key `ui.workspace_layouts` (by project directory, at most 20 entries, most recently used first) |
| Canvas viewport | Across restarts | Canvas file (`SetViewport`) |
| Canvas selection, session scroll position and follow state, input box draft, document cursor and scroll, page filters | In-process, restored after switching projects and routes | Memory |
| Window position, size, fullscreen | Across restarts | Settings key `ui.window` |

### Performance design

**Budgets**: the reference machine is macOS Apple Silicon, release build, 120 Hz or 60 Hz display. Frame times are measured by real-window benchmarks (`crates/ui/examples/{canvas_bench,chat_bench}.rs`); work counts (rebuilt nodes, refreshed rows, projection count) are asserted in CI with `TestAppContext`.

| Scenario | Budget |
|---|---|
| 1000 nodes + 3000 edges (including long edges spanning the whole graph, 10% image nodes) panning, zooming and dragging | Frame time p95 ≤ 16.7 ms, p99 ≤ 33 ms |
| The same, fit the whole graph (1000 nodes visible at once) | p95 ≤ 16.7 ms |
| Opening that canvas to the first frame | ≤ 500 ms |
| Interface update after committing a single canvas command (including an Agent modifying one node) | `ui` side projection ≤ 2 ms, visible on the next frame |
| Select all, marquee-select 1000 nodes | ≤ 50 ms |
| A session of 1 million characters in total (including a single 300,000-character reply, 100,000 characters of thinking, 50 tool cards with large parameters or long output) streamed at about 6000 characters / second | Frame time p95 ≤ 16.7 ms; input box keystroke to paint p95 ≤ 16.7 ms |
| Opening that session until the last screen is visible | ≤ 300 ms |
| Scrolling in that session | Frame time p95 ≤ 16.7 ms |
| Cold start to an interactive home page | Against the baseline in [migration plan §1.2](../../migration/MIGRATION_PLAN.md#12-metrics-measure-the-baseline-first-then-set-targets) |

**Canvas pipeline**:

1. `CanvasView` is an O(1) `Arc` snapshot; nodes and edges are copy-on-write `Arc<Node>` and `Arc<Edge>`. `CanvasProjection` caches a `NodeViewModel` per node ID (title, type label, summary truncated to 200 characters, ports, run state, thumbnail handle, quote summary) and the corresponding `GraphNode`.
2. Incremental path: the `CanvasChange` carried by `CanvasChanged` lists added, removed and modified nodes and edges, and the projection rebuilds only these. Resubscription, reload and first open take the full path: compare against the previous snapshot item by item with `Arc::ptr_eq`, and do not rebuild items with the same pointer.
3. Call `GraphData::replace` only when node positions, sizes, ports, hierarchy or edge sets change; changes to body, title, run state or quotes only update the `NodeViewModel` and notify the canvas entity, and `node-graph` does not rebuild indexes. Viewport changes (pan, zoom) do not trigger projection.
4. Reference index (`ReferenceIndex`): rebuild the adjacency lists in O(V + E) when a semantic snapshot change or a node's reference order changes (node → incoming projected lines, outgoing projected lines and the sorted list of reference sources by `data.referenceOrder`); hover and selection highlighting of related nodes and lines, connection legality pre-checks and selection handle matching are all O(degree) and never scan the whole graph.
5. Three-tier detail by zoom: `node-graph`'s `detail_level` returns `DetailLevel::Full` (full node cards) at zoom ≥ 0.5 and `DetailLevel::Simplified` below 0.5; under `Simplified`, `ui`'s `node_renderer` layers further by the current viewport zoom: 0.25–0.5 draws only the title bar and status color, zoom < 0.25 draws only a color block and status dot, and no text is laid out. `node-graph` only calls `node_renderer` for nodes in the visible area plus a 200 px margin.
6. Node body rendering reads only the `NodeViewModel`: it does not parse Markdown, read files or format JSON. Images decode in the background to the display size (by device pixel ratio and target size tier), queued by viewport visibility priority, and decoding tasks not yet started are cancelled as soon as a node leaves the viewport plus margin; decoded results are cached by "path + content revision + size tier" up to 256 MiB, evicted least recently used.
7. Per-frame preview of dragging, marquee selection and zooming happens inside `node-graph`, with zero host work per frame; one command is committed on release. Edge animation pauses automatically while the viewport moves.
8. Run progress and task events are merged per frame in `AppState` and then update the `NodeViewModel` of the corresponding nodes; multiple node state changes in the same frame notify the canvas entity only once.
9. The node list and outline in the left sidebar use virtual lists, with counts taken from the projection.
10. `node-graph` already has a spatial index, viewport culling and an item-comparing `replace` (`library/node-graph/src/data.rs`); when a benchmark misses the target, locate the cause per the [node-graph performance baseline](../../../issues/node-graph-performance-baseline.md) and fix it in `node-graph`, not work around it in `ui`.

**Conversation pipeline**:

1. `TranscriptModel` is the only state entity of the session view; row types are in [AI assistant](#ai-assistant). Rows are handed to GPUI Kit `MessageScrollerState` (a GPUI `ListState` virtual list with variable row heights, trailing scroll, and following when within 48 px of the bottom).
2. Long replies are split at Markdown block boundaries: when a segment accumulates more than 8 KB, close the segment at the next block boundary; never split inside a code fence, and bring reference-style link definitions forward into each segment. Each segment has one `TextViewState`, and only the last segment receives `push_str` (GPUI Kit parses appended content on a background thread); closed segments no longer change, and the list calls `remeasure_items` only for changed rows. New segments are appended with `append`.
3. Streaming deltas (`AgentEvent::Text`, `Thinking`, `CommandOutput`) go into a buffer first and are flushed at most once per frame, notifying only the session entity; the input box is a separate entity and is not notified during streaming.
4. While streaming, the thinking card renders only the duration and the last 3 lines; when done it collapses to "Thought for n seconds"; expanding builds the full rows with the same segment-splitting rules.
5. Tool card parameters and results are shown as highlighted JSON up to 16 KB (truncated to 20 lines / 4 KB by default, expandable), and as a plain-text scrolling view with a copy button above 16 KB; the command output card keeps only the last 200 lines, with full output shown line by line in a virtual list in the side drawer. Patch approval uses GPUI Kit `DiffState`: above 3 files or 500 lines it calls `set_file_collapsed` to fold by file by default, sets upper bounds with `with_syntax_max_line_length` and `with_inline_max_line_length`, highlights in the background, and parses a file only when expanded.
6. Code block highlighting without streaming jank: the active streaming tail renders via `gpui_kit::base::text::TextView::new(&state).code_block_highlighter(|_| Vec::new())` to disable `syntect` and avoid re-parsing every frame while streaming; once a segment is closed at the 8 KB block boundary (or a historical pre-parsed block is already closed), that row switches to `gpui_kit::component::text::TextView::new(&state)`, directly reusing the `syntect` backend registered automatically by `gpui-component` (`gpui-base` caches coloring results per block on `CodeBlock`, so each closed code block of at most 8 KB is colored at most once, with no new third-party dependency). Markdown images cache the natural size of the most recent 512 images through `TextView::image_source` to reserve height and prevent scroll jitter, staying lazy during streaming.
7. When opening a session or resubscribing, the `SessionSnapshot` messages are split into segments and pre-parsed on a background thread; the rows needed for the last screen are built and displayed first, and the remaining rows are spliced in with `splice` as they are completed in the background, keeping the scroll anchor from jumping.
8. Follow rules: within 48 px of the bottom, trail new content; after the user scrolls up, stop trailing and show a "Back to latest" button with a count of new content; enable a soft fade at the bottom of the message stream with `MessageScroller::with_bottom_fade(colors.surface.panel)`, avoiding hard text clipping at the top edge of the input box; sending a message returns to the bottom and resumes trailing; the end of streaming, an error or an arriving approval is announced to assistive technology through `LiveRegion`.
9. Text fade-in applies only to blocks newly appended in the active streaming tail: use `TextViewMotion::default().with_stream_fade(Duration::from_millis(280)).with_stream_fade_stagger(Duration::from_millis(10))` (or the built-in 280 ms / 10 ms cadence of `gpui_kit::component::text::TextView::stream_fade(true)`); it turns off automatically when `cx.reduce_motion()` is on.

**`rem` scaling and cache invalidation**: interface scaling (`ui.fontScale`, 85–125, default 100) updates `cx.theme().font_size` from `style.font.size_md` (14 px) multiplied by `fontScale / 100` and drives `window.rem_size()`, re-applying the scaling immediately after every `theme::install` so it is not overwritten. `MessageScrollerState` row heights (calling `remeasure`), virtual list measurements and canvas node card layout metrics include `rem_revision` in their invalidation key (GPUI Kit `CommandState` already re-measures internally with `rem_size`), so scaling changes cause no clipping or alignment drift.

### Visual and interaction experience

Visuals, motion, material effects and interaction are treated equally, each with an explicit API owner and acceptance items, and follow the desktop design and coding guidelines of GPUI Kit.

**Visual and structure**:

- Every view is implemented against prototype frames (dark and light versions): layout, hierarchy, spacing, corner radius, shadows, font size and weight, icons and text. Prototype frame IDs are in [Prototype and design source](#prototype-and-design-source).
- Colors, corner radii, shadows, spacing and font sizes come only from `AppTheme` and `cx.theme()` tokens, and control sizes use the style's default tier; `px(...)` is used only for physical geometry (canvas measurement coordinates, 1 px hairlines, bitmap bounds). Bare hex values, `rgb`/`rgba` and `hsla` literals are forbidden in interface code.
- Nested surfaces follow the concentric corner radius relation (`inner ≈ max(0, outer - gap)`); adjacent regions get hairlines drawn by a single boundary owner, avoiding double lines; lists, tables and forms of the same kind establish stable vertical alignment ridges (fixed column widths for icons, titles, states, numbers and trailing actions); scrollbars hug the edge of the actual scroll region, with content padding inside the scroll container.
- Icons use the Lucide icon set bundled with GPUI Kit, sized by control tier. Icon-only buttons must have accessible names, with a `Tooltip` when the meaning is not obvious.
- Every list, table and panel has a designed empty state (illustration or icon, explanation, primary action), loading state (skeleton or shimmer, not a full-page spinner; no fake loading when switching between ready settings pages) and error state (text, error number, retry).
- The hover, active, focus, disabled and selected states of components follow `Components / 06 · Component Variants`; the selected state is expressed by the item's own surface fill, foreground color or font weight, and no web-style single side bar is added to the left of sidebar or list items; the focus ring shows only during keyboard navigation (`focus_visible`) and is not clipped by an ancestor's `overflow_hidden()`.
- Numbers use tabular figures (task progress, counts, times, quotes); long text is truncated with an ellipsis on one line and shows its full content on hover.
- Semantic division of labor: `Button` is used for all in-app commands and in-page navigation (with `ghost` or `outline` for low emphasis), and `Link` only for external URLs (GitHub repository, tutorial, feedback links); the `primary` variant is granted only to the default Enter submission action in decision areas, never because a button sits in the top right or is the only button; the semantic colors of `Tag` / `Badge` (success / warning / error) stay scarce, and ordinary metadata uses neutral colors.

**Materials, level shadows and highlight effects (`Precision` vs `Tactile`, surface by surface)**:

All surface effects strictly consume the tokens provided by [theme](theme.md) (`AppTheme::shadow`, `AppTheme::top_highlight`, `style.material.backdrop_blur`, `colors.surface.scrim`) and never hand-write shadow or highlight literals in `ui`. `AppTheme::shadow(Elevation::...)` already merges `top_highlight()` as the last `BoxShadow`, so callers only apply `theme.shadow(Elevation::...)` and must not additionally stack `top_highlight()` (`AppTheme::top_highlight()` is only for surfaces without an outer shadow):

| Surface layer | `Precision` (restrained flat) | `Tactile` (light tactile depth) | Where used |
|---|---|---|---|
| Base surface | `surface/canvas` / `surface/panel` + 1 px single-owner hairlines, no shadow | Same as Precision, layered by lightness steps | Home page, workspace three columns, settings page background |
| Control surface | `theme.shadow(Elevation::Control)` (Precision returns an empty list, bounded by `border/default`) | `theme.shadow(Elevation::Control)` (including outer shadow and 1 px top inner highlight) | Primary buttons, selected segmented items, the creation input container |
| Canvas node card | `theme.shadow(Elevation::Node)` (Precision returns an empty list, bounded by `border/default`; selection adds `border/focus`) | `theme.shadow(Elevation::Node)` (including outer shadow and 1 px top inner highlight) | All canvas node cards and group title bars |
| Canvas floating controls | `theme.shadow(Elevation::Panel)` (empty list) + `surface/panel` + hairlines (`backdrop_blur = 0`) | `theme.shadow(Elevation::Panel)` (including outer shadow and inner highlight) + `surface/raised` (`style.material.backdrop_blur > 0` indicates translucent material; when the current `gpui-pre 0.3.15` has no element-level blur API, fall back uniformly to high-opacity `surface/raised` + hairline layering) | Selection toolbar, zoom controls, minimap, the return-to-nodes hint bar |
| Overlays and modals | `theme.shadow(Elevation::Popover)` (the only soft shadow level Precision keeps) + a modal backdrop of `colors.surface.scrim` fading in | `theme.shadow(Elevation::Popover)` (including outer shadow and inner highlight) + `colors.surface.scrim` | B2 add node, A7 command palette, C3/A4/D dialogs, side drawer panels, notification toasts |
| Conversation boundary transition | `MessageScroller::with_bottom_fade(colors.surface.panel)` | Same as Precision | Where the bottom edge of the AI assistant message stream meets the input box |

**Motion system and `gpui_kit::base::motion` placement**:

All application motion is managed centrally by `crates/ui/src/motion.rs` with a duration ladder (`Fast = 100 ms` / `Normal = 180 ms` / `Emphasis = 260 ms`), the standard `Easing` (`Easing::EaseOut` / `Easing::EaseIn` / `Easing::EaseInOut` or `Easing::CubicBezier`), and reads the system `cx.reduce_motion()` state synchronized by `gpui_kit::init(cx)`; all animations must use GPUI Kit built-in primitives, and scattered self-built loop timers are forbidden:

| Category and scenario | Duration | Primitive / API | Performance and degradation constraints |
|---|---|---|---|
| Micro-interactions (hover, press, switch, select) | 100–150 ms | GPUI style states + `gpui_kit::base::motion::Easing` | Transition only color and opacity; on interruption reverse smoothly from the current sampled value |
| Sidebar collapse and expand (240 ↔ 72 px) and split reset | 180 ms | `gpui_kit::base::motion::Transition` + `Easing::EaseOut` | Instant switch under `cx.reduce_motion()` |
| Overlays (B2, `@`/`/` menus, context menus, selection toolbar, C7 drag ghost card, toasts) | Enter 120–150 ms / exit 90–110 ms | `gpui_kit::base::motion::Presence` (fade in + 4 px offset) | Unmount after the exit completes per `PresencePhase`; open response ≤ 50 ms |
| Collapse and expand (thinking cards, tool JSON, file tree directories, settings accordions) | 180 ms | `Transition` / `Presence` driving progress into `gpui_kit::base::motion::MotionReveal::new(id, progress, child)` | Do not render hidden subtrees after collapsing |
| Dialogs and side drawer panels (A4/A7/C3/D dialogs, history/automation/output drawers) | 150–180 ms | `Presence` + `colors.surface.scrim` fade in | Work with `FocusTrapElement` so exit does not stall focus return |
| Cold-start light entrance of the first screen (`ui.startupAnimation`) | Total ≤ 260 ms | `Stagger` (30 ms steps) + `Presence` (greeting / creation box / quick start cards fading in staggered) | Triggered only once asynchronously after the first interactive frame, and **never blocks the cold-start interactive time**; skipped entirely when the switch is off or reduced motion is on |
| Streaming text and thinking shimmer | 280 ms fade in + 10 ms word stagger | `TextViewMotion::default().with_stream_fade(280 ms).with_stream_fade_stagger(10 ms)` / `TextView::stream_fade(true)` + `ShimmerText` + `MessageScroller::with_bottom_fade` | Applies only to new blocks in the tail; `ShimmerText` stops immediately when thinking ends; fade-in turns off automatically under `cx.reduce_motion()` |
| State pulse and one-shot highlight feedback | 1.2 s loop while running; 450–600 ms once when adding/locating | `gpui_kit::base::motion::Keyframes` | The running node status dot and the three-dot pulse before the AI's first character exist only while active; the C9 new node outline flash, approval arrival and automation result location highlight stop after one run |
| Canvas related edge flow | Low-frequency dashed phase advance | `node_graph::EdgePresentation::with_animated` (controlled by `general.canvasEdgeAnimationEnabled`) | Applies only to hovered or selected active edges; pauses automatically while the viewport pans or zooms; zero frame requests when there is no active edge or reduced motion is on |

All motion adheres strictly to three red lines: ① honor the system "reduce motion" (switch to instant changes, keep color and semantic feedback, disable `Keyframes` / `Shimmer` / `Stagger` / flowing edges); ② on interruption reverse smoothly from the current sampled value without jumping back to an old endpoint; ③ **zero redraw when idle** (zero frame requests and zero resident timers when the window is unfocused, the route is switched away from, tasks are complete or no animation is active).

**Interaction and copy principles**:

- Every input gets visible feedback within one frame; asynchronous operations show an in-progress state within 100 ms and prevent repeated submission; operations taking over 1 second show progress or stage text.
- Long tasks never open modals; they enter the task queue and can be cancelled at any time: stop generation, cancel a generation task, cancel import and export, cancel full-text search and replace, cancel fetching the model list.
- Canvas edits are undoable; deleting files, assets, sessions, plugins or local models uses `AlertDialog` confirming each object, with the title and confirm button naming the object and the verb (such as "Delete 'main flow.canvas'?" + "Delete", not "Are you sure?" + "OK"), and cancel does not call `app`. Commands that open a dialog, a side drawer panel or need further input end with a single ellipsis `…` (not `...`).
- All operations are reachable by shortcut or the command palette, and key or destructive actions are not hidden as hover-only; the same logical command shares the same `Action` and enabled policy across the toolbar, context menu, native menu and shortcut; every interactive view's `FocusHandle` explicitly sets `.tab_stop(true)`, modal overlays use `FocusTrapElement`, the Tab order matches the visual order, and Escape closes the topmost overlay and returns focus to the trigger.
- Inline form validation: validate on blur, show errors under the field, and disable the primary button when required fields are missing with the reason stated on hover.
- Drag and drop: receptive areas highlight on drag in, the drop point shows a ghost preview (C7), and a prohibited cursor is shown when not receptive.
- Non-interrupting notifications: success hints appear only when the result is not directly visible, disappear after 4 seconds and may carry "Undo"; error notifications stay until the user dismisses them or an operation succeeds.
- Input methods: during composition, Enter, Escape and arrow keys go to the input method; the candidate window follows the caret.
- Context menus and shortcut hints share one source: menu items show `Kbd` on the right; when changing shortcuts or switching language, call `cx.bind_keys` before `cx.set_menus` so native menu shortcuts stay in sync.

**Interaction budgets**:

| Interaction | Budget |
|---|---|
| Opening a popover, menu or dialog | ≤ 50 ms |
| Command palette open to first-screen results | ≤ 50 ms; each keystroke filters in ≤ 16 ms (the index is built in the background and the foreground only matches) |
| Tab switch | ≤ 100 ms, preserving view state |
| Route switch (home, projects, assets, settings) | ≤ 100 ms, showing cached data first and refreshing next |
| A settings item taking effect (theme, scaling, language) | The next frame |

### Shortcuts

Shortcuts are per platform: ⌘ on macOS and Ctrl on Windows and Linux. Editing shortcuts are handled by the corresponding controls. Users can change keys in the "General" settings; changes are stored in `general.canvasShortcuts.<action>` (legacy key names, preserving unknown entries), and at startup, on a key change or on a language switch, call `cx.bind_keys` before `cx.set_menus`.

| Scope | Shortcuts |
|---|---|
| Global | ⌘K command palette, ⌘P quick open, ⌘, settings, ⌘N new project, ⌘O open project, ⌘W close tab, ⌘⇧T reopen closed tab, ⌘⇧] / ⌘⇧[ switch tabs, ⌘1–9 jump to the nth tab, ⌘B left sidebar, ⌘J AI assistant, ⌘\ toggle split |
| Canvas | See "Keyboard and clipboard" in [Canvas](#canvas) (the default key table matches `master:apps/web/src/lib/canvasShortcuts.ts`) |
| Documents | ⌘S save, ⌘F find, ⌘⇧F project full-text search and replace, ⌘/ switch source and rich text |
| AI assistant | ⌘L focus the input box, Enter send / queue while running, ⌘Enter steer while running, ⇧Enter newline, ⌘. stop generation, ↑ edit the previous message when the input box is empty |

### Localization

- All visible text goes through `t!("key")`; keys are named `area.component.item`, and the language set matches `master:packages/i18n/src/locales/`, namely `en` (fallback language) and `zh-CN`. Entry files are split by area at `crates/ui/locales/<area>.yml`, and the keys, `en` and `zh-CN` text and reused legacy keys are recorded per task in the [ui task sheet](../../migration/tasks/ui.md).
- **Error code mapping**: every stable error code corresponds to the key `error.<code>`; unmapped codes show a generic error with the code and are caught by tests. Text fills placeholders with the `AppError` `params` and shows `id` as the error number. `external_message` is shown as a quotation below the localized sentence and does not replace it. The "Events and errors" section of each business module document lists the codes that need localization; codes needing dedicated wording are given text in the table below or in the `errors.yml` task of the task sheet.
- **Task stage mapping**: the stage code `StageCode` of `TaskProgress` corresponds to the key `task.stage.<code>`, with the same rules as error codes; without a stage code only progress is shown. When `fraction()` is `None`, indeterminate progress is shown. The code syntax is in [types](types.md#stable-codes).
- Text provided by plugins comes from the plugin package's `i18n/*.json` and follows the host language; it falls back to English when missing.
- Accessible labels may stay in English.

The handoff entries for [workspace](workspace.md) and [canvas](canvas.md) follow. The legacy dictionaries are at `master:packages/i18n/src/locales/{en,zhCn}.json`.

| Key | en | zh-CN |
|---|---|---|
| `canvas.group.default_name` | Group | 分组 |
| `workspace.file.external_modified` | This file changed on disk. | 磁盘上的文件已修改。 |
| `workspace.file.external_removed` | This file is no longer at its original location. | 文件已不在原位置。 |
| `workspace.file.reload` | Reload from disk | 从磁盘重新载入 |
| `error.app.workspace_watcher_unavailable` | File change notifications are unavailable. You can still reload from disk. | 文件变更通知暂不可用。仍可从磁盘重新载入。 |
| `workspace.delete.permanent_confirmation` | Permanently delete {path}? | 永久删除 {path}？ |
| `workspace.delete.permanent_recursive_confirmation` | Permanently delete {path} and everything in it? | 永久删除 {path} 及其中的全部内容？ |
| `error.workspace.invalid_path` | This path uses an unsupported name or format. | 路径中含有不支持的名称或格式。 |
| `error.workspace.outside_root` | This path is outside the workspace. | 路径超出了工作区。 |
| `error.workspace.symlink_rejected` | This operation cannot use a symbolic link or junction. | 此操作不能通过符号链接或目录联接点执行。 |
| `error.workspace.unsupported_filesystem` | The file system cannot safely perform this operation. | 当前文件系统无法安全执行此操作。 |
| `error.workspace.unsupported_entry` | This file or directory type is unsupported. | 不支持这种文件或目录类型。 |
| `error.workspace.not_found` | The file or directory no longer exists. | 文件或目录已不存在。 |
| `error.workspace.already_exists` | A file or directory already exists at the destination. | 目标位置已存在文件或目录。 |
| `error.workspace.busy` | Another operation is using this file or directory. Try again when it finishes. | 另一项操作正在使用该文件或目录，请稍后重试。 |
| `error.workspace.revision_conflict` | The file changed or was moved. Reload it or save a copy. | 文件已修改或移走。请重新载入或另存副本。 |
| `error.workspace.copy_incomplete` | The copy stopped before it finished. Files already copied are still present. | 复制未完成，已复制的文件仍保留。 |
| `error.workspace.protected` | This operation is blocked. Check the target and confirm again if needed. | 此操作已阻止。请核对目标，必要时重新确认。 |
| `error.workspace.settings_corrupt` | Settings could not be read. The original file was kept. | 无法读取设置内容，原始文件已保留。 |
| `error.workspace.invalid_settings_value` | The saved setting has an unsupported format. | 已保存的设置格式不受支持。 |
| `error.workspace.archive_limit` | The archive exceeds the size or entry limit. | 压缩包超过大小或条目数量限制。 |
| `error.workspace.permission_denied` | Openflow does not have permission to perform this operation. | Openflow 没有执行此操作的权限。 |
| `error.workspace.io` | The file operation failed. | 文件操作失败。 |
| `error.workspace.cancelled` | The operation was cancelled. | 操作已取消。 |
| `error.workspace.file_too_large` | This file exceeds the import size limit. | 文件超过导入大小限制。 |
| `error.workspace.invalid_range` | The file read range is invalid. | 文件读取范围无效。 |
| `error.workspace.invalid_archive` | The archive is damaged or contains unsupported entries. | 压缩包已损坏或包含不支持的条目。 |
| `error.workspace.project_in_use` | Another Openflow process is editing this project. | 另一个 Openflow 进程正在编辑此项目。 |
| `error.app.invalid_project_archive` | This project archive has no canvas that can be opened. | 项目包没有可打开的画布。 |
| `error.canvas.not_canvas` | This file is not an Openflow canvas. | 此文件不是 Openflow 画布。 |
| `error.canvas.invalid_document` | The canvas file has an invalid structure. | 画布文件结构无效。 |
| `error.canvas.invalid_node_id` | A node has an invalid or duplicate ID. | 画布包含无效或重复的节点标识。 |
| `error.canvas.node_not_found` | This node no longer exists. | 该节点已不存在。 |
| `error.canvas.not_movable` | One or more selected nodes cannot be moved. | 所选节点中有节点无法移动。 |
| `error.canvas.missing_dimensions` | Wait for the nodes to finish rendering, then try again. | 请等待节点显示完成后重试。 |
| `error.canvas.json` | The canvas JSON could not be read or written. | 无法读取或写入画布 JSON。 |
| `error.canvas.clipboard_invalid` | This node selection cannot be pasted. Copy it again and retry. | 无法粘贴这组节点，请重新复制后重试。 |
| `error.canvas.stale_arrangement` | The canvas changed during layout. Run layout again. | 排版期间画布已变化，请重新排版。 |
| `error.canvas.edge_not_found` | This connection no longer exists. | 该连线已不存在。 |
| `error.canvas.ambiguous_edge_id` | Multiple connections use the same ID. | 多条连线使用了同一个标识。 |
| `error.canvas.invalid_command` | This canvas edit cannot be applied. | 无法应用这次画布编辑。 |
| `error.canvas.invalid_query` | The canvas query is invalid. | 画布查询无效。 |
| `error.canvas.invalid_query_cursor` | The canvas query cursor is invalid. | 画布查询的分页游标无效。 |
| `error.canvas.stale_query_cursor` | The canvas changed. Start the query again. | 画布已变化，请重新开始查询。 |
| `error.canvas.query_budget` | The query result is too large. Narrow the query and retry. | 查询结果过大，请缩小查询范围后重试。 |

- `canvas.group.default_name` reuses the legacy key `分组` (Group). When creating a group, the caller submits the localized name with `CanvasCommand::Group`.
- `workspace.delete.permanent_confirmation` follows the confirmation semantics of the legacy key `确定删除文件“{0}”？此操作无法撤销。` (Delete file "{0}"? This cannot be undone.) with the original positional parameter mapped to `path`.
- `workspace.delete.permanent_recursive_confirmation` corresponds to the legacy key `确定删除文件夹“{0}”及其全部内容？此操作无法撤销。` (Delete folder "{0}" and all its content? This cannot be undone.) with the original positional parameter mapped to `path`.
- When a save conflict has already occurred, keep using the conflict text and actions. The two external change status entries above are used only for watch-verified hints.

### Theme

Tokens, styles and palettes are provided by [theme](theme.md), and `ui` handles reading and writing the preference and mounting, see [theme requirements for other modules](theme.md#requirements-for-other-modules).

- At startup, run `gpui_kit::init` before the first frame, then through a shared helper call `theme::install(registry.resolve(&preference, system), cx)` first, and immediately apply `ui.fontScale` with `Theme::update(cx, |theme| theme.font_size = px(style.font.size_md.as_f32() * f32::from(font_scale) / 100.0))` (ensuring every theme, palette or system light/dark switch does not overwrite the user's scaling), and never modify `Theme::global_mut` directly.
- The system appearance is taken from the window appearance and observed for changes; GPUI 0.3.15's window appearance always has a value, so `System` mode always passes the window appearance and never `None`.
- Interface scaling (`ui.fontScale`, 85–125, in 5 steps, default 100, whose base corresponds to the theme's `style.font.size_md = 14 px`) drives `window.rem_size()`, and tokens are no longer additionally multiplied by font scaling; after a change, increment `rem_revision` and invalidate caches affected by `window.rem_size()`.
- Focus ring width and offset, disabled opacity, pressed displacement and overlay opacity use GPUI Kit defaults until [theme](theme.md#open-questions) has tokens for them, and no literals are written in `ui`.
- Desktop conventions: buttons use the default cursor and only external `Link`s use a pointing hand.

### Component mapping

The table maps the Element Plus components and in-house interface components used in `master` to GPUI Kit 0.12 (`gpui-component` 0.12.0). Rules:

- **Use directly**: use the GPUI Kit component and do not copy or rewrite its implementation in `ui`.
- **Compose**: assembled from multiple Kit components, with only the composition logic written in `ui`.
- **Draw**: the Kit has no corresponding component, so it is drawn in `ui` or a `library/` control package, with colors, sizes and shadows from [theme](theme.md)'s `AppTheme`.

Sizes uniformly use the Kit's `Size` tiers, and the default tier is decided by the visual style, see [theme size tiers](theme.md#size-tiers). The legacy version's 301 `size="small"` occurrences are not mapped one by one and uniformly follow the default tier. Usage is counted by tag; the recheck commands are: `git grep -h -o -E "<el-[a-z-]+" master -- '*.vue' | sort | uniq -c | sort -rn`; function calls such as `ElMessage` are counted with `git grep -h -o -E "ElMessage(Box)?|ElNotification|ElLoading" master -- apps/web/src packages | sort | uniq -c`.

| Element Plus (master) | Usage | GPUI Kit | Handling |
|---|---|---|---|
| `el-button` / `el-button-group` | 598 / 5 | `Button`, `ButtonGroup` | Use directly; variants primary, default, secondary, ghost, outline, danger, plus icon-only buttons. In-app commands always use `Button`, not `Link`. In the Kit, Large and Medium have the same height |
| `ElMessage` / `ElNotification` | 336 / 8 | `Notification` | Use directly; success, warning, error, info, shown through the `Root` notification layer |
| `el-input` (including `type="textarea"`) | 112 | `Input`, `Textarea`, `InputGroup` | Use directly; prefix and suffix use `InputGroupAddon` |
| `el-form` / `el-form-item` | 27 / 104 | `Form`, `Field` | Use directly; labels on the left or above, error text below the control |
| `el-dropdown` / `el-dropdown-item` | 20 / 89 | `DropdownButton`, `PopupMenu`, `ContextMenu` | Use directly; the canvas and file tree context menus use the same menu set |
| `el-select` / `el-option` / `el-option-group` | 50 / 85 / 10 | `Select`, `Combobox` | Use directly; use `Combobox` where filtering is needed |
| `el-alert` | 72 | `Alert` | Use directly; Info, Success, Warning, Error |
| `ElMessageBox` | 70 | `AlertDialog` | Use directly; delete confirmations state the target and scope |
| `el-dialog` | 57 | `Dialog` (`DialogHeader`, `DialogContent`, `DialogFooter`) | Use directly |
| `el-text` | 52 | `Label` | Use directly; text hierarchy uses `text/*` tokens |
| `el-slider` | 51 | `Slider` | Use directly |
| `el-switch` | 35 | `Switch` | Use directly |
| `el-popover` | 35 | `Popover`, `HoverCard` | Use directly |
| `el-input-number` | 35 | `NumberInput` | Use directly |
| `el-table` / `el-table-column` / `el-table-v2` | 9 / 35 / 1 | `DataTable`, `Table` | Use directly; use `DataTable` (virtualized) for lists with a variable or potentially large row count |
| `el-card` | 34 | `GroupBox` | Use directly |
| `el-tag` | 28 | `Tag` | Use directly |
| `el-radio-group` / `el-radio-button` / `el-radio` | 23 / 25 / 11 | `RadioGroup`, `Radio`, `ToggleGroup` | Use directly; `el-radio-button` corresponds to `ToggleGroup` |
| `el-tooltip` | 20 | `Tooltip` | Use directly |
| `el-checkbox` / `el-checkbox-group` | 18 / 5 | `Checkbox` | Use directly |
| `el-scrollbar` | 17 | `Scrollable` | Use directly |
| `el-tabs` / `el-tab-pane` | 4 / 10 | `TabBar`, `Tab` | Use directly; Underline and Segmented variants |
| `el-progress` | 10 | `Progress`, `ProgressCircle` | Use directly |
| `el-segmented` | 7 | `TabBar` (Segmented), `ToggleGroup` | Use directly |
| `el-image` / `el-image-viewer` | 6 / 5 | None | Draw: an image element plus a `Dialog`-based viewer supporting zoom, pan, switching and Escape to close |
| `el-divider` | 6 | `Separator` | Use directly |
| `el-tree` | 5 | `Tree` | Use directly |
| `el-popconfirm` | 5 | `Popover` + `Button` | Compose |
| `el-color-picker` | 4 | `ColorPicker` | Use directly |
| `el-collapse` | 4 | `Accordion`, `Collapsible` | Use directly |
| `el-input-tag` | 4 | `Input` + `Tag` | Compose |
| `el-skeleton` / `ElLoading` | 3 / 5 | `Skeleton`, `Spinner`, `Shimmer` | Use directly; prefer skeletons and shimmer for loading |
| `el-pagination` / `el-empty` / `el-badge` / `el-link` | 2 / 2 / 2 / 1 | `Pagination`, `Empty`, `Badge`, `Link` | Use directly |

| In-house component (master) or prototype component | GPUI Kit | Handling |
|---|---|---|
| `components/agent/conversation/messageList.vue`, `attachmentList.vue` | `MessageScroller`, `Message`, `Bubble`, `Attachment` | Use directly; the row model is managed by `TranscriptModel` |
| Thinking cards, tool call cards (`Agent/ToolCall`), plan checklist (`Agent/Todo`), command cards | `Collapsible`, `Shimmer`, `Progress`, `Tag`, `Button` | Compose |
| Patch approval card (`Agent/PatchApproval`) | `diff` (`Diff`, `DiffState`, `DiffFile`), `Button`, `Tag` | Compose; large patches fold per file through `DiffState::set_file_collapsed` |
| `components/agent/mentionMenu.vue`, `skillMenu.vue`, the command palette | `Command`, `List` (`ListState::searchable(true)`) | Use directly |
| `components/settings/panels/general/keyInput.vue` | `Kbd` | Use `Kbd` for display; key recording is drawn in-house |
| `components/settings/**` | `Settings`, `SettingPage`, `SettingGroup`, `SettingField` | Use directly |
| Sidebar, window title bar, status bar, accessibility live announcements | `Sidebar`, `TitleBar`, `StatusBar`, `LiveRegion` | Use directly |
| Workspace three columns and split | `h_resizable`, `TabBar` | Compose; the prototype has a fixed three-column layout, so `DockArea` is not used |
| Project cards, project rows, asset cells, settings table rows | `GroupBox`, `Table`, `Tag`, `Badge` | Compose; layouts follow the prototype `Screen Components` |
| `components/videoPlayer.vue` | None | Draw: the picture is provided as frames by [media](media.md), and controls use `Button`, `Slider`, `Tag` |
| Canvas nodes and edges | None | Drawn by [node-graph](node-graph.md) and `ui` |

The visual designs of each component in both styles, light and dark modes, and the four size tiers are on the `Components` page of the Figma file.

### Frame composition for video and offscreen previews

Video and offscreen scenes obtain immutable, tightly packed CPU RGBA8 frames from `app`. Frame composition belongs to the view entities inside the window. Business modules manage the decoding clock, the rendering device and input authorization. Cross-platform composition uses the bitmap path GPUI already has.

1. First validate the dimensions, the checked byte count `width × height × 4` and the pixel limit. Video display is at most 1920 on each side and 1920×1080 pixels, preserving orientation and aspect ratio; interactive scene previews are at most 1024 per side. Capture, screenshots and export use their own business sizes.
2. Each dynamic view keeps only the currently displayed image, one latest frame to be converted and at most one conversion task or completed result. The background swaps the red and blue channels of a valid RGBA8 frame once and constructs the BGRA `RenderImage` GPUI needs. Each image ID binds only immutable pixels. The next window paint adopts at most one new result, using `gpui_kit::img` composition.
3. Before adopting a new result, check it against the view generation, source and frame sequence number. Late results are rejected when the project, source or view changes, when the view is closed, or when the player seek generation changes; camera updates from the same scene source are merged and completed frames adopted by increasing sequence number. The last valid frame may be kept when no new frame has arrived yet.
4. When changing frames, hiding or closing a view, call `Window::drop_image` in an update of the window that owns the atlas, removing old `RenderImage`s that are no longer displayed. Dropping the Rust `Arc` does not evict the atlas. Dynamic frames are owned exclusively by one window, and static thumbnails are managed by the existing cache.
5. Playback is woken by the backend's latest frame notification, and offscreen rendering by input and visible-state changes. Paused media adopts only one update after seeking; when a view is hidden it pauses and drops the subscription. Scenes submit previews only inside the real viewport and at `ZoomTier::Full`, and cancel and release dynamic frames when leaving. Zero timed redraws when idle. On GPU, device or decoding failure, show the corresponding recoverable state and never write to the project.

### 3D and plugin views

In a semantic project, the panorama, lighting and multi-angle preview entries are in the image-gen Inspector; an adopted framing image is shown in the structural input of that node. See [project-model decision 17](project-model.md#key-decisions).

- [scene](scene.md) owns its device and provides bounded-readback `PreviewFrame`s, displayed per the [frame composition spec](#frame-composition-for-video-and-offscreen-previews). Offscreen previews and captures for panorama, lighting and multi-angle are delivered separately. The home page and canvas entries of Previz start a separate Bevy editor window through `app`, and process and release verification are in the [Previz spec](previz.md#process-and-window). The two paths are accepted separately.
- Plugin `UiTree`: mapped to a fixed component set and theme tokens; plugins may not specify arbitrary styles or scripts; tree nodes and depth are limited; events are returned as `UiEvent`.

### Platform ports and windows

| Port | Implementation |
|---|---|
| `Dialogs` | `rfd` asynchronous dialogs: choose folder, choose file, choose save location (returning `SaveTarget`); only one save dialog at a time; operation confirmation uses GPUI Kit `AlertDialog`, waiting for the user's choice through a foreground channel |
| `FileManager` | macOS `open -R`, Windows `explorer /select,`, Linux opens the containing directory |
| `UrlOpener` | GPUI `open_url` |
| `Notifications` | GPUI Kit notifications when the window is focused; system notifications when unfocused (controlled by the "Notifications" setting) |
| `ClipboardAccess` | GPUI clipboard |

- Window: minimum 960×600; remembers position, size and fullscreen (`ui.window`), corrected into the current display bounds when restored. No system tray (consistent with `master:apps/desktop/src/index.ts`), and automation tasks run only while the application is open.
- Single instance: uses per-user local endpoints of `interprocess` (Unix domain sockets / Windows named pipes), passing only bounded typed launch requests (working directory and at most 20 validated `openflow://` links). The endpoint does not accept remote connections; on Unix it verifies the peer's effective user, and on Windows it relies on the local namespace of named pipes. When two instances start at once, the binding race decides the first instance and the loser retries connecting; the second instance exits with code 0 only after receiving the running instance's receipt confirmation, and reports an error and exits non-zero on timeout or authorization failure. A stale endpoint after a crash is reclaimed by `reclaim_name` or rebuilt by retrying. Cold-start links are queued and dispatched in order after the home page and `AppState` are ready; warm-start links are dispatched through the same queue. Before plugin assembly is ready, install links show a "not available" hint and do not perform installation. Acceptance covers the same OS user, simultaneous start, forwarded confirmation, timeout and crash restart.
- Closing the window: when there are unsaved documents or a failed canvas save, ask first (save, do not save, cancel), then `App::shutdown`.

### Installation, updates and the legacy data directory

The interface presents updates per the installation channels in [migration plan §3.2](../../migration/MIGRATION_PLAN.md#32-distribution-and-legacy-data-directories), with `.deb` showing a system package manager hint. Channels, endpoints and signing public keys are injected through build-time metadata; channels that support in-app updates are checked, downloaded and signature-verified by `app` in the background, and the UI shows the state through `update_status`, `check_update`, `download_update`, `install_update` and `AppEvent::UpdateChanged`. Development builds or builds without an update source show a genuine unavailable state and do not fake "up to date". `app` resolves the platform standard data directory and an explicit `--data-dir`, and exposes the actually effective data, installation and log paths to the UI after startup; "About" shows the result of `StoragePaths` directly. It does not detect, copy or migrate Toonflow or `data/` next to a legacy installation; existing files stay as they are, and users can explicitly specify the data root and open projects.

### Logging

- `info`: application start and exit, window creation, and the interface duration of project open and close.
- `debug`: user operation category and duration (fixed names such as `action = "canvas.run"`), route switches, resubscription count.
- `warn`: unmapped error or stage codes (logged once per code), rendering degradation (thumbnail decode failure, 30 consecutive frames over budget).
- `trace`: per-frame counts (rebuilt nodes, refreshed rows).
- Never record prompts, replies, file content, file paths, URLs or secrets.

## Contracts

`ui` is a leaf (executable) with no Rust public API; its contract is the executable interface, the conventions for using `app` and the implementation of platform ports.

### What this module provides

- The executable `openflow` (entry `crates/ui/src/main.rs`); an internal `[lib]` (`src/ui.rs`) is also declared in `crates/ui/Cargo.toml` only for `crates/ui/tests/` integration tests and `crates/ui/examples/` benchmarks to import production views, and exposes no public API to other workspace crates.
- Command line: `openflow [--data-dir <path>] [--workspace <path>] [--log-level <level>] [<openflow://...>]`. Uses the platform standard user data directory by default; development builds that need the repository root's `data/` pass `--data-dir` explicitly and never read the repository or installation directory implicitly.
- Protocol: `openflow://` links (to install plugins, skills, etc.), accepted both on cold start and by a running instance.
- Implements the five ports of `PlatformPorts`: `Dialogs`, `FileManager`, `UrlOpener`, `Notifications`, `ClipboardAccess`.

### Required ports

Business calls use `app::AppHandle` and the event subscription interface; required interfaces are in [Requirements for other modules](#requirements-for-other-modules). Tests assemble with the `test-support` feature of `app` (`app::test_support::{TestAppHarness, RecordingPlatformPorts, ScriptedTextProvider, ScriptedMediaProvider}`), see [app interface support interfaces](app.md#ui-support-interfaces).

### Events and errors

`ui` consumes `AppEvent` and `AppError` and translates them into view state and hints:

- Every stable error code has a text key; user-recoverable errors offer the corresponding action (retry, re-read, save as).
- External change hints follow `AppEvent::ExternalChange` and the state obtained by resubscription. A reload action is offered, and an explicit confirmation is requested first when there are unsaved edits. When the watch is degraded, manual reload is still offered.
- Save conflicts offer re-read, save as and a confirmed overwrite. Attempting to delete the last canvas shows the `app.last_canvas` text. Corrupt settings and IO errors are prompted separately, keeping the recoverable original or edit buffer.
- When the same project is already open in another process, `workspace.project_in_use` is shown and the user may close the other project and retry.
- Tasks awaiting approval, terminal states and unknown results of paid requests are shown respectively. With an unknown result, the review state is presented to avoid resubmitting an unconfirmed request.
- Delete-type operations (nodes, canvas files, documents, assets, sessions, plugins, local models) use a confirmation specific to that operation in `ui`, with no "Allow all"; cancel does not call `app`.
- The plan checklist shows each step's `pending`, `in_progress` and `completed` from `Checklist` events, restored from the session snapshot after resubscription.
- Command and patch approval cards show the full command, the working directory and whether it runs without the sandbox (prominently flagged when it does), and patches show changes by file. After a request is answered the card becomes inactive until it is removed; an invalidated request is removed from the panel, and a late answer is shown as inactive instead of as an error. Session files from `master` and the old `.agent/sessions` directory are outside project session loading; a damaged or unsupported supported file appears as read-only and shows the `agent.session_invalid` text when opened.

### Data formats

`ui` owns no persistent files. All interface and client settings are read and written through the nested path interface of `AppHandle::settings` / `update_settings` (`SettingsPatch::with_path`) under the top-level `settings` object of `settings.json` (such as `["settings", "ui", "theme"]`, `["settings", "general", "canvasShortcuts", ...]`), compatible in place with `master:apps/web/src/stores/settings.ts` and `legacy-settings.json`; new interface keys go under `["settings", "ui", ...]`, and unknown root keys, unknown nested keys and legacy keys not consumed (such as `general.canvasLayoutMode`, `general.canvasCompositingEnabled`, `ui.mobileScale`, `ui.radius`, `helloCompleted`) are preserved as-is.

| Key | Content | Source |
|---|---|---|
| `ui.language` | Interface language (`system` / `en` / `zh-CN`, etc.) | Legacy key |
| `ui.theme`, `ui.primaryColor`, `ui.radius` | Appearance mode, accent override, legacy corner radius (preserved only) | Legacy keys, mapping in [theme](theme.md#requirements-for-other-modules) |
| `ui.fontScale` | Interface scale percentage (85–125, in 5 steps, default 100), driving the rem base | Legacy key |
| `ui.startupAnimation` | Startup animation switch (default `true`) | Legacy key |
| `ui.theme_style`, `ui.theme_palette` | Visual style (`precision` / `tactile`), palette (`graphite` / `paper` / `tide`) | theme spec |
| `ui.window` | Window position, size, fullscreen | `ui` |
| `ui.workspace_layouts` | Per project: tabs, center mode, column widths, split ratio, file tree expansion state (at most 20 entries) | `ui` |
| `ui.projects.view`, `ui.home.tips_dismissed`, `ui.document.autosave`, `ui.developer_unlocked` | Page and developer entry preferences | `ui` |
| `general.agentNotificationsEnabled`, `general.assetFoldersExpanded`, `general.canvasEdgeAnimationEnabled`, `general.canvasEdgeColorMode`, `general.canvasEdgeColor`, `general.canvasShortcuts`, `general.nodeMenu` | General and canvas settings | Legacy keys |
| `documentExtensions`, `personalization.memoryEnabled`, `agentNodeTools`, `agentSystemPrompt`, `mediaCostReminders`, `ffmpeg.mode`, `ffmpeg.source` | Document associations, personalization, Agent tool permissions, cost reminders and FFmpeg | Legacy keys |

API keys are saved to the local credentials file by `app`, and `settings.json` keeps only provider configuration and opaque credential references; reads happen in the background on demand, and `app.credential_store_unavailable` is returned when the file is unreadable or corrupt. Legacy keychain entries migrate on first access. Toonflow keys do not need migration.

### Concurrency and threading

All views and state are on the foreground thread. Asynchronous work calls `AppHandle` through `cx.spawn`; the event pump awaits events in the background and dispatches them per frame in the foreground. Markdown parsing, code highlighting, image decoding, session segmenting and command palette indexing run on background threads, and results only replace content when they return to the foreground. Foreground work per frame stays under 4 ms (counted in benchmarks).

### Stability

The dependency on `app` is limited to `AppHandle`, `AppEvent` and re-exported types; view internals may change at any time.

## Requirements for other modules

- **`app`**: provide [document sessions](app.md#document-sessions), the [global asset library](app.md#global-asset-library), [canvas run orchestration](app.md#canvas-run-orchestration), [interface support interfaces](app.md#ui-support-interfaces) (re-exports, synchronous reads of pending interactions, progress merging, sessions/skills/automation, `mention_candidates`/`resolve_mention`, project overview/rename/export of unopened projects/`project_export_file_name`, new canvas and layout, provider and model settings, media balance and quotes, `test-support` test assembly), [project full-text search and replace](app.md#project-full-text-search-and-replace) and [personalization documents and local memory](app.md#personalization-documents-and-local-memory); implementation is in [app task sheet §9](../../migration/tasks/app.md#9-ui-support-interfaces). Connector operations are in [`issues/app-connectors-integration.md`](../../../archive/issues/app-connectors-integration.md).
- **`media`, `scene`, `previz`**: check the delivery conditions of each in [app media and scene assembly](../../migration/tasks/app.md#10-media-and-scene-assembly) in order; the UI calls only `app`.
- **`plugins`, `local-models`**: the corresponding interfaces are integrated after the module and its `app` assembly are delivered; before that the interface shows an unavailable explanation and data is preserved as-is.
- **`node-graph`**: provide host interaction and edge presentation extensions (`GraphEvent::CanvasDoubleClicked`, `GraphEvent::NodeHovered`, `EdgePresentation` with visibility / custom highlight color / external highlight set / low-frequency dashed flow animation that pauses on pan and zoom, `GraphController::fit_with_max_zoom`, see the [node-graph spec](node-graph.md#provided) and [node-graph task sheet T10](../../migration/tasks/node-graph.md#t10-host-interaction-and-edge-presentation-extensions)); when benchmarks miss the budget, optimize in `node-graph`, see [Performance design](#performance-design).
- The "Events and errors" of business modules must list all stable codes, from which `ui` generates the key table; new codes must be synced to `ui`.

## Acceptance and tests

UI integration tests run `cargo test -p ui` using `#[gpui_kit::test]`, `gpui_kit::test::{TestWindowExt, TestSupportExt, TestInput, TestAppContextExt}` and the `test-support` assembly of `app` (test files import Kit types explicitly as needed and do not write `use gpui_kit::*;` to avoid shadowing `#[test]`; custom testable elements put `.id(...).test_support()` before `.track_focus(&handle)`).

- **Dependency boundary**: `cargo metadata --locked --no-deps --format-version 1` confirms that `ui`'s direct workspace dependencies are only `app`, `logging`, `node-graph`, `theme` and `rich-text`; GPUI does not appear twice in `cargo tree -d`.
- **Localization completeness**: all `t!` keys exist in `en` and `zh-CN`; all stable error codes have an `error.<code>` key (the script collects them from module contracts); placeholders match; text at reused legacy keys matches the legacy dictionaries; no three-dot ellipsis `...` and no Chinese left in English resources.
- **Screen behavior** (UI integration tests, grouped by screen):
  - Home and projects: the three project choices of the creation input, attachment limits and text restore, quick start cards, task queue cancellation, Agent activity jumps; project grid and list, search, sort, pagination, rename, exporting an unopened project package, relocate, delete with the Trash option unchecked or checked (rejected for the current project, and cancel makes no app call); refusal of a legacy project with zero writes and the AI migration entry; the four directory states of new project (missing, not writable, empty, non-empty with an instruction); A5 language switching.
  - Asset library: import and cancel, multi-select ordinals, folder creation and rename, save to asset library, delete confirmation and cancel, viewer keyboard operations, drag into canvas and Escape cancel, undo after adding.
  - Workspace: preview tab replacement and pinning, same-name parent paths, close and ⌘⇧T reopen, mode switching and split, save guards when leaving documents/projects, saving and restoring column widths and collapsed state, file tree virtualization and 200 ms filtering with multi-select batch progress, export project package and cancel, state restoration after project switching.
  - Canvas: the three empty states, selection, dragging committing only on release, Alt/⌥⌘ drag copy as one undo batch, connecting and invalid connections, selection handles, context menus, clipboard (image bitmap, stale tokens, cross-project rejection, plain-text paste), undo and redo, all keyboard shortcuts, the add node popover and `general.nodeMenu`, arrange canvas and undo arrange, the three run scopes, stop, quote labels, cost reminder confirmation dialog, result pending review and review task.
  - Documents: the three views switching on a shared buffer, four encodings saved with the original encoding, rejection over 20 MiB or for binaries, 400 ms auto-save, the four conflict handlings, overwrite second confirmation, the two external modification cases and re-reading on blur, fallback to source when rich text is unsupported, the open method dialog and `documentExtensions`, project full-text search cancellation and limits, diff preview and stoppable replacement.
  - AI assistant: streaming, stop, queueing and steering (Enter / ⌘Enter), queue edit withdrawal, slash commands and skill menus, `@` reference and asset mentions with multi-output selection, long paste converted to a text attachment and restored, question multi-field forms and skipping, the three plan review buttons, goal bar, three replies to command and patch approvals, expired approvals, the unsandboxed hint, node tool control, subagent switching and returning, conversation history and last session protection, branching, automation create/edit/delete and result jumps.
  - Settings: reading, writing and persistence of every section, revision conflict re-read, success and failure of fetching the model list, custom request headers and thinking tiers, media balance refresh and cost reminders with legacy `.ts` delete confirmation, personalization instructions and local memory view/edit/delete, general shortcut recording and conflict validation with 3-level node menu editing, connector testing, log queries and diagnostic export, developer overlay and system prompt placeholder validation.
- **Interaction scripts and scaling**: every view tests pointers, keyboard, focus order (`focused()`), Escape closing overlays and returning focus, and cancel paths through `TestWindowExt`; use `TestInput::compose_text` / `commit_text` to verify Enter does not send during IME composition; use `simulate_window_resize`, `simulate_window_scale_factor_change` and `ui.fontScale` (85% / 100% / 125%) to verify no clipping, alignment ridges and virtual list row re-measurement under `rem` scaling.
- **Work counts** (CI): changing the body of a single canvas node rebuilds only 1 `NodeViewModel` and does not call `GraphData::replace`; viewport changes cause zero projections; resubscribing a 1000-node canvas rebuilds no unchanged nodes; hover highlighting is O(degree); streaming appends refresh only the last row per frame; input box keystrokes do not notify the session entity.
- **Performance benchmarks** (require a real window and GPU, marked in CI as needing an environment): the output of `cargo run -p ui --release --example canvas_bench` and `--example chat_bench` is checked item by item against the budget table in [Performance design](#performance-design); cold start duration.
- **Preview references**: with a fake asset loader, verify workspace images display normally, rejected paths and remote images show only placeholders, and links enter the host handling flow; fragmented input and whole-segment input produce the same final Markdown.
- **External changes**: file modification and removal, reload confirmation with an unsaved buffer, resubscription restore hints and watch degradation.
- **Delete confirmation**: every delete entry needs a confirmation specific to that operation, with the title and button naming the target and verb; cancel does not call `app` (asserted with a fake port that records calls).
- **Subscription recovery**: simulate lagging events, panel reopening and project switching, and verify that pending approvals, terminal states, results pending review and node run states are presented accurately after re-fetching the snapshot.
- **Plugin UI**: component coverage of `UiTree` rendering, rejection of invalid trees, event return.
- **Theme, motion and design guidelines**: light and dark tokens cover all components, with no hard-coded colors, corner radii or shadows (a script scans `crates/ui/src` for color literals, non-geometric `px(` and self-built animation timers); in-app commands always use `Button` rather than `Link`; legacy `settings.ui.{theme,primaryColor,fontScale}` nested paths map correctly; verify that switching theme/appearance does not reset `ui.fontScale`; verify that when reduced motion is enabled with `set_reduce_motion_preference(ReduceMotionPreference::Reduce, cx)`, `Presence`/`MotionReveal`/`Stagger`/`Keyframes`/`TextViewMotion`/`EdgePresentation::with_animated` all switch instantly and idle state makes zero frame requests; verify that `Precision` and `Tactile` present their material differences correctly per surface layer through `AppTheme::shadow(Elevation::...)` and `style.material.backdrop_blur` (without stacking `top_highlight()` twice).
- **Visual**: capture dark and light versions against the prototype per the delivery scope of [ui task sheet §7](../../migration/tasks/ui.md#7-final-acceptance); the full acceptance covers 116 frames. Record differences and handling, and add `insta` layout snapshots once key view structures are stable.
- **Platform**: build and launch on macOS, Windows and Linux respectively, and have a real person verify pinyin composition, the candidate window, submission and cancellation in the source, rich-text and AI input boxes with an input method; verify high DPI, native menus (`cx.set_menus` after `cx.bind_keys`), shortcuts, protocol links and single instance.
- **Release**: install, upgrade and uninstall on each platform in a temporary directory or a clean machine, checking signature verification, rejection of corrupt updates, the package manager channel of `.deb`, legacy root discovery, and preservation of both data copies when old and new roots coexist.

## Open questions

- **App Store** (owner question): if a Mac App Store release is added, re-verify sandbox requirements; DMG is used for now.



- **Native texture sharing**: listed as a separate optimization, and whether to introduce it is decided by the platform verification in [scene](scene.md). Video and offscreen scene acceptance use the CPU frame path.
