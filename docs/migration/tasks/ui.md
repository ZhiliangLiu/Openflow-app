# ui task specification

## 1. Overview

`ui` is the executable entry point and GPUI view layer of the Openflow desktop app. It owns the home page, projects, the global asset library, the workspace (canvas, documents, split view, AI assistant), full-page settings, the global command palette, native menus, localization, theme mounting, declarative plugin rendering and the `PlatformPorts` implementation. All business logic, file writes and settings persistence go through `app::AppHandle`; it does not depend on business crates directly, and does not use `std::fs` to read or write user data. Screen design, performance budgets, visual interaction constraints and interface contracts are defined by the [ui module specification](../modules/ui.md) and the [app module specification](../modules/app.md); this document covers only the step-by-step construction, file ownership and acceptance commands.

This work order records the implementation steps delivered before the semantic cutover. Task 5A in the [project-model implementation plan](../modules/project-model.md#implementation-plan) removes the legacy project and session paths from normal loading: opening a legacy project is refused before any write with the AI migration entry, and session files from `master` or the old `.agent/sessions` directory stay outside project session loading. Current compatibility rules are in [MIGRATION_PLAN §4](../MIGRATION_PLAN.md#4-data-compatibility-and-performance-acceptance).

Terms used in this document:

| Term | Meaning |
|---|---|
| Prototype frame ID | The node ID of each screen's dark / light versions in the Figma file `Openflow` (`DoruiFxLIlXrBfCn0tEFkG`), `Theme / 05 · Screens`; the full index is in [ui specification › Prototypes and design sources](../modules/ui.md#prototype-and-design-source). |
| Kit theme | `gpui_kit::component::Theme`; projected by `theme::install` and adjusted through `Theme::update` for `font_size` (which drives `window.rem_size()`). `Theme::global_mut` must not be modified directly. |
| Workload counter | Deterministic statistics recorded by `crates/ui/src/perf.rs` (rebuilt node count, `GraphData::replace` call count, projection count, transcript refresh rows, session notification count), asserted by CI under `TestAppContext`. |
| Detail level | `node-graph`'s `DetailLevel::{Full, Simplified}`, plus the color-block layer that `ui` further distinguishes under `Simplified` when `zoom < 0.25`. |
| Tail follow | `MessageScrollerState` automatically follows newly appended content within 48 px of the bottom; when the user scrolls up, following stops and the "back to latest" affordance is shown. |

## 2. Implementer rules

1. Work in a separate git worktree based on the `rust` branch. Change only the paths listed in this task's "Files" column; when another file must change, stop and report. Do not create any `mod.rs` files (use Rust 2018+ sibling module files such as `src/state.rs`, `src/canvas/nodes.rs` uniformly).
2. Write no comments in code (`//`, `///`, `//!`, `/* */`), and no `#` comments in TOML and YAML manifests. Attributes such as `#[expect(..., reason = "...")]` are not comments and must not be used to hide unhandled intermediate warnings.
3. Production code must not use `unwrap()`, `expect()`, `panic!`, `unreachable!`, `todo!`, `unimplemented!`, `unsafe`, or indexing that can go out of bounds (use `.get(...)`, iterators, `zip`). Test code may use `unwrap()` and `assert!`.
4. Use only the dependencies declared by `UI-1`. Do not import `gpui`, `gpui-pre`, `gpui-component`, `gpui-base`, `gpui-shell`, or any business crate other than `app` and `logging`; always import GPUI types through `gpui_kit` re-exports and business types through `app` re-exports. Do not call `std::fs` directly to read or write user data.
5. Strictly follow [crates/ui/AGENTS.md](../../../crates/ui/AGENTS.md) and the rules in `.agents/skills/gpui-kit` and `.agents/skills/gpui-kit-design-guides`:
   - `render()` must be pure: do not modify state, call `cx.notify()`, create `Entity` or `FocusHandle`, or register `cx.subscribe`/`cx.observe` or `cx.spawn` inside `render()`.
   - Use `h_flex().items_stretch().size_full()` for full-height multi-column rows (sidebar + content, the three workspace columns, master-detail splits); set `flex_1().min_w_0().min_h_0()` on shrinkable scrolling sub-containers; scrollbars belong to the edge of the scrolling container, and padding is written inside the scrolling container.
   - Use stable business-domain `ElementId`s for repeated, interactive and scrolling elements (such as `canvas_id.as_u64()`, `document_id.as_u64()`, node IDs, session files, static keys); list indices and translated text are forbidden.
   - Interactive views call `.tab_stop(true)` explicitly on their `FocusHandle`; modal layers use `FocusTrapElement`; Escape closes the topmost overlay and returns focus to the trigger.
   - Use `Button` for all in-app commands and in-page navigation (choose `ghost` / `outline` for low emphasis); `Link` is only for external URLs; `primary` is granted only to the default `Enter` submission of a decision area; the selected state fills with the item's own surface rather than drawing a left vertical bar.
   - Take colors, corner radii, shadows, highlights, backdrop blur, spacing and font sizes only from `AppTheme` / `cx.theme()` tokens (`AppTheme::shadow`, `AppTheme::top_highlight`, `style.material.backdrop_blur`, `colors.surface.scrim`) and rem scaling helpers (`p_2`, `gap_3`, `text_sm`); hexadecimal/`rgb`/`rgba`/`hsla` literals are forbidden; `px(...)` is only for documented physical geometry (canvas coordinates, 1 px hairlines, bitmap sizes, the base font size).
   - All motion must go through `crates/ui/src/motion.rs` and `gpui_kit::base::motion::{Presence, MotionReveal, Keyframes, Stagger, Transition, Easing}`, `TextViewMotion`, `ShimmerText`, `MessageScroller::with_bottom_fade` and `node_graph::EdgePresentation`, respecting the system "reduce motion" setting and **zero idle repaint**; self-built looping timers scattered in views are forbidden.
   - Shortcut bindings (`cx.bind_keys`) must come before building the native menus (`cx.set_menus`); after every `theme::install` the current `ui.fontScale` (based on `style.font.size_md = 14 px`) must be reapplied immediately, and caches affected by `window.rem_size()` must be invalidated through `rem_revision` (`MessageScrollerState::remeasure`, node card measurement).
   - All visible copy goes through `t!("area.component.item")`; commands that open a dialog or a slide-over panel end with a single ellipsis `…` (not `...`); delete-type `AlertDialog`s name the specific object and verb (for example "Delete \"Main flow.canvas\"?" + "Delete"), never offer a generic "agree to all", and cancel does not call `app`.
6. Always emit structured fields through `logging::{info!, debug!, warn!, trace!}`, do not override the default target, and never use `println!`, `eprintln!` or `dbg!`; never log prompts, replies, file content, file paths, URLs or secrets.
7. UI integration tests use `#[gpui_kit::test]` and `gpui_kit::test::{TestWindowExt, TestSupportExt, TestInput, TestAppContextExt}`, with test files importing Kit types explicitly as needed; `use gpui_kit::*;` is forbidden (it shadows Rust's built-in `#[test]`); custom testable elements place `.id(...).test_support()` before `.track_focus(&handle)`; backends uniformly use `app::test_support::{TestAppHarness, RecordingPlatformPorts, ScriptedTextProvider, ScriptedMediaProvider}`.
8. Before writing code, read the `master` files listed by the task with `git -C <primary checkout path> show master:<path>`; read only behavior and legacy i18n keys, and never paste TypeScript.
9. Every task must pass the commands in its "Completion conditions" at the end. Intermediate tasks may show `dead_code` warnings on unwired `pub(crate)` items and must not suppress them; after wave 4b merges, `cargo clippy -p ui --all-targets --locked -- --deny warnings` must report zero warnings.

## 3. Dependency graph and parallel waves

Dependencies:

- `UI-2`, `UI-3`, `UI-4` and `UI-P` need `UI-1`.
- `UI-5` needs `UI-2`, `UI-3` and `UI-4`.
- `UI-6`, `UI-7` and `UI-8` need `UI-5` (they proceed in parallel; `UI-6` and `UI-7` start against the `U1` stubs and the `U9` fakes before `app`'s `U2` and `U6` merge).
- `UI-9`, `UI-10`, `UI-11a` and `UI-13` need `UI-5` and `UI-P`.
- `UI-12` needs `UI-11a` (merging first, independently of `UI-11b`).
- `UI-11b` needs `UI-9`, `UI-11a`, `UI-12` and [node-graph task specification T10](node-graph.md#t10-host-interaction-and-edge-presentation-extensions).
- `UI-14`, `UI-15a`, `UI-16`, `UI-17`, `UI-18`, `UI-19`, `UI-20` and `UI-21` need wave 3c (`UI-11b`, `UI-12`, `UI-13`, `UI-10`); the corresponding real `app` implementation tasks are in parentheses, and work can start against the `U1` contract stubs and the `U9` test fixtures before they merge.
- `UI-15b` needs `UI-15a` and `app`'s `U2`, `U3`, `U4` and `U11`.
- `UI-F` needs `UI-1` and is accepted with synthesized frame fixtures; it can be delivered before the media and scene business implementations.
- `UI-22` needs wave 4b, `UI-F` and [app U14](app.md#u14-player-and-media-tool-assembly). `UI-24` may come before or after; `UI-22`'s playback and local processing acceptance uses a configured system FFmpeg.
- `UI-23` and `UI-24` need wave 4b and their respective business assembly.
- `UI-25a` needs wave 4b, `UI-F` and [app U15](app.md#u15-offscreen-scene-preview-and-framing). `UI-25b` needs wave 4b and [app U16](app.md#u16-white-model-preview-sessions-and-canvas-assembly). The two are accepted separately.
- `UI-26` needs wave 4b (native menus and packaging do not depend on undelivered modules; no rework is needed after wave 5 integrates).
- `UI-27` runs the first acceptance round after waves 0–4b and `UI-26` are complete. After wave 5 merges, rerun the final acceptance and verify wave 5's real capabilities.

| Wave | Tasks that can run in parallel | Must be merged before starting | Cross-module prerequisites ([app task specification §9](app.md#9-ui-support-interfaces) and others) |
|---|---|---|---|
| 0 | `UI-1` scaffolding, cross-module stub signatures and dependency locking | None | `app` `U1` (provides all re-exports and method stubs) |
| 1 | `UI-2` i18n and error/stage mapping, `UI-3` platform ports, `UI-4` app state bridge and preferences, `UI-P` performance fixtures and benchmark skeleton | `UI-1` | `UI-4` needs `U2` before merging; `UI-P` needs `U9` |
| 2 | `UI-5` home shell, routing and motion policy, `UI-6` home page A1 and the blockout previs entry, `UI-7` projects page and new project A2–A6/A8, `UI-8` global command palette A7 | Wave 1 (`UI-6`–`UI-8` can proceed in parallel with `UI-5` against `UI-1` pre-declared signatures and merge after `UI-5`) | Real integration for `UI-6`/`UI-7` needs `U2` and `U6` |
| 3a | `UI-9` workspace shell and tabs, `UI-10` file tree and outline, `UI-11a` canvas incremental projection and reference index, `UI-13` canvas save conflicts and external changes | `UI-5`, `UI-P` | `UI-9` export needs `U6` |
| 3b | `UI-12` node card skeleton, thumbnail cache and basic built-in nodes | `UI-11a` | None |
| 3c | `UI-11b` canvas panel interaction, edge presentation and the 1000-node benchmark | `UI-9`, `UI-11a`, `UI-12` | `U6`, `U7`, [node-graph T10](node-graph.md#t10-host-interaction-and-edge-presentation-extensions) |
| 4a | `UI-14` document panel and full-text search and replace, `UI-15a` session transcript model and the million-character benchmark, `UI-16` asset library and image viewer, `UI-17` run orchestration and generation nodes/cost confirmation/B3, `UI-18` settings shell/appearance/general/personalization/developer/about, `UI-19` text and media models/balance, `UI-20` connector settings, `UI-21` logs and diagnostics | Wave 3c | `UI-14` needs `U5`/`U10`; `UI-16` needs `U7`; `UI-17` needs `U8`; `UI-18` personalization needs `U11`; `UI-19` needs `U4`; complete `UI-20` operations follow [`issues/app-connectors-integration.md`](../../../issues/app-connectors-integration.md) |
| 4b | `UI-15b` full AI assistant view (cards, composer, history, automations) | `UI-15a` | `U2`, `U3`, `U4`, `U11` (`agentNodeTools`) |
| Independent prerequisite | `UI-F` frame compositing shared by video and offscreen preview | `UI-1` | None |
| 5 | `UI-22` video/audio playback and media nodes, `UI-23` plugins page and `UiTree`, `UI-24` FFmpeg and local model settings, `UI-25a` offscreen preview, `UI-25b` previs | Wave 4b; `UI-22` and `UI-25a` also need `UI-F` | `UI-22` needs `U14`; `UI-25a` needs `U15`; `UI-25b` needs `U16`; the rest follow each task's prerequisites |
| 6 | `UI-26` native menus, window state, single instance, protocol links and packaging/update UI → `UI-27` acceptance | The first round needs waves 0–4b and `UI-26`; full acceptance also needs wave 5 | The `app` interfaces used in the first round and `node-graph` T10 are accepted; `UI-20` is accepted per its own availability conditions |

**File ownership and conflict avoidance rules**:

- Shared manifests and entry files (the root `Cargo.toml`, `Cargo.lock`, `crates/ui/Cargo.toml`, `crates/ui/src/main.rs`, `crates/ui/src/ui.rs` and the sibling parent module files `src/{state,shell,home,workspace,canvas,document,agent,settings}.rs`, `src/canvas/nodes.rs`) are **modified only by `UI-1`** (`main.rs` gets one explicit additional change in `UI-26` when single-instance forwarding is wired). `UI-1` creates all source stub files at once, pre-declares all cross-wave `pub(crate)` dispatch signatures (node body dispatch, settings section dispatch, menu and window guard entry points, left sidebar asset and video viewer entry points) and all 21 empty locale files `crates/ui/locales/<area>.yml`; every later task only fills in its own files and never modifies shared manifests or cross-task files.
- Locale conflict avoidance: each task edits only its own `crates/ui/locales/<area>.yml` (such as `errors.yml`, `shell.yml`, `home.yml`, `canvas.yml`, `local_models.yml`), using `rust-i18n`'s `_version: 2` format merged at compile time, avoiding parallel merge conflicts.
- `Cargo.lock` is serialized: `UI-1` syncs the latest `Cargo.lock` from the `rust` branch before updating the lock file, and serializes lock file updates with `U1` in `tasks/app.md`.
- Merge strategy: after each wave, the `ui` owner merges that wave's branches in order and runs the "Completion conditions" of every task in the wave, recording first-round and post-wave-5 evidence separately per [§7 Final acceptance](#7-final-acceptance).

## 4. Final file tree

| Repository root path | Responsibility | Owning task |
|---|---|---|
| `Cargo.toml`, `Cargo.lock` | Register and pin `rfd`, `rust-i18n`, `tokio` and `image` as workspace dependencies | `UI-1` |
| `crates/ui/Cargo.toml` | Declare the internal `[lib] path = "src/ui.rs"` and `[[bin]] name = "openflow"`, enable `gpui-kit`'s `assets`/`syntect` (development dependency `test-support`) and `app`'s development feature `test-support` | `UI-1` |
| `crates/ui/src/main.rs` | Ultra-thin executable entry: parse the CLI, forward to the single instance and call `ui::run` | `UI-1`, `UI-26` |
| `crates/ui/src/ui.rs` | Library root: declare all private and `pub` modules, `rust_i18n::i18n!("locales", fallback = "en")` and the `run` bootstrap function | `UI-1` |
| `crates/ui/src/cli.rs` | CLI argument parsing (`--data-dir`, `--workspace`, `--log-level`, `openflow://`) | `UI-1` |
| `crates/ui/src/i18n.rs` | Locale resolution and switching, `localize_error`, `localize_stage`, legacy key compatibility helpers and the completeness check entry point | `UI-2` |
| `crates/ui/src/platform.rs` | Implement the five `PlatformPorts` ports (`rfd` dialogs, GPUI `AlertDialog` confirmation, file manager, link opening, notifications, clipboard) | `UI-3` |
| `crates/ui/src/perf.rs` | Workload counters (atomic counts/snapshot), frame time statistics (p50/p95/p99) and the `rem_size` invalidation version | `UI-P` |
| `crates/ui/src/bench_fixtures.rs` | Deterministic fixture generator (1000-node + 3000-edge canvas with references, 1,000,000-character streaming session, headless test window startup helper; shared by `tests/` and `examples/`, no `mod.rs`) | `UI-P` |
| `crates/ui/src/motion.rs` | Unified motion policy `MotionPolicy`, duration tiers, standard `Easing`, system reduce motion and `Presence`/`MotionReveal`/`Keyframes`/`Stagger` helpers | `UI-5` |
| `crates/ui/src/state.rs` | State parent module declarations and exports | `UI-1` |
| `crates/ui/src/state/app_state.rs` | The `AppState` entity, `EventPump` background subscription, per-frame event coalescing, `ResyncRequired` recovery, project session and local model/ASR readiness state | `UI-4` |
| `crates/ui/src/state/preferences.rs` | The `UiPreferences` entity, 500 ms coalesced commits (reading and writing nested `settings.*` paths through `SettingsPatch::with_path`), `app.conflict` re-read and replay, and theme/`ui.fontScale` synchronization | `UI-4` |
| `crates/ui/src/state/errors.rs` | The `ErrorCenter` entity, 5-second merging and counting of the same code and object, recoverable notifications and blocking dialog dispatch | `UI-4` |
| `crates/ui/src/shell.rs` | Shell parent module declarations and exports | `UI-1` |
| `crates/ui/src/shell/root.rs` | `AppShell`, `Route`, the home shell `HomeShell` (smooth 240/72 px `Sidebar` transition, collapse on narrow windows), global shortcuts, focus management and the notification/error layer | `UI-5` |
| `crates/ui/src/shell/command_palette.rs` | Global command palette (A7, ⌘K / ⌘P, prefixes `>`/`@`/`#`, 10,000-item scan cap, background index and ≤ 16 ms filtering) | `UI-8` |
| `crates/ui/src/shell/menu_and_window.rs` | Native menus (`cx.set_menus` after `cx.bind_keys`), `AppMenuBar` fallback, window geometry restoration, single instance and `openflow://` queue, update UI | `UI-26` |
| `crates/ui/src/home.rs` | Home parent module declarations and exports | `UI-1` |
| `crates/ui/src/home/home.rs` | Home page (A1: greeting, creation input, 10 placeholder phrases, attachment rules, 4 quick-start cards, 3 continue-creating cards, task queue, agent activity, tip cards, `ui.startupAnimation` staggered entrance) and the blockout previs home entry | `UI-6`, `UI-25b` (wiring real scene operations) |
| `crates/ui/src/home/projects.rs` | Projects page (A2/A3 grid and list, search, sort, paging, rename, export, relocate, remove), A5 welcome and A6 empty state | `UI-7` |
| `crates/ui/src/home/new_project.rs` | New project dialog (A4/A8 directory check, non-empty with prompt offers "Remove prompt and open") | `UI-7` |
| `crates/ui/src/home/assets.rs` | Global asset library (C4 folder tree, filter counts, virtual grid, multi-select numbering, detail column, "Save to asset library" dialog) | `UI-16` |
| `crates/ui/src/home/asset_viewer.rs` | C5 image viewer (zoom/pan/switch/Escape) and the C6 video viewer shell | `UI-16` (C5), `UI-22` (C6 frame wiring) |
| `crates/ui/src/home/plugins.rs` | Local plugin management page (install, enable/disable, configure, export/share, uninstall confirmation) | `UI-23` |
| `crates/ui/src/workspace.rs` | Workspace parent module declarations and exports | `UI-1` |
| `crates/ui/src/workspace/workspace.rs` | `WorkspaceShell` (title bar, tab row, left/center/right `h_resizable` three columns, split toggle, status bar, leave save guard, project archive export) | `UI-9` |
| `crates/ui/src/workspace/tabs.rs` | Tab model (preview tab replacement and pinning, duplicate parent paths, context menu `TabAction`, 20-entry close stack, drag reordering) | `UI-9` |
| `crates/ui/src/workspace/file_tree.rs` | Left sidebar file tree (virtualization, 200 ms recursive filtering, canvases expanded to nodes, multi-select batch progress, 650 ms drag-hover expansion, keyboard and context menus) and the outline | `UI-10` |
| `crates/ui/src/workspace/search.rs` | Project full-text search and replace panel (⌘⇧F, `search_project_text` / `replace_project_text`, `Diff` preview, stoppable replace) | `UI-14` |
| `crates/ui/src/canvas.rs` | Canvas parent module declarations and exports | `UI-1` |
| `crates/ui/src/canvas/projection.rs` | `CanvasProjection`, `NodeViewModel` cache, `Arc::ptr_eq` incremental updates, `ReferenceIndex` (O(degree) adjacency and reference order) and three-tier zoom classification | `UI-11a` |
| `crates/ui/src/canvas/panel.rs` | `CanvasPanel` (`node-graph` host, `EdgePresentation` visibility/coloring/flow animation, three empty states, toolbar, zoom, minimap, selection toolbar, selection connect handles, add node B2, context menus, shortcuts, clipboard and drag and drop C7/C9) | `UI-11b` |
| `crates/ui/src/canvas/save_status.rs` | Canvas save state, conflict dialog (reload/save copy/second confirmation overwrite), external change banner and manual reload after watch degradation | `UI-13` |
| `crates/ui/src/canvas/node_card.rs` | Generic node card skeleton (three detail tiers, `AppTheme::shadow(Elevation::Node)`, title rename, ports, reference highlight, status dot `Keyframes` breathing) and the 256 MiB viewport-priority LRU thumbnail decode cache | `UI-12` |
| `crates/ui/src/canvas/nodes.rs` | Built-in and plugin node dispatch (routes by node type to `basic`/`generation`/`media_nodes`/`scene_nodes`/`truman_map`/`plugin_ui`) | `UI-1` |
| `crates/ui/src/canvas/nodes/basic.rs` | Text node, image node and group node views and tool operations | `UI-12`, `UI-25a` (wiring the three image tools) |
| `crates/ui/src/canvas/nodes/generation.rs` | Image generation, video generation (including the 6 modes and `retake`), audio generation and text generation views, reference order `{{ref N}}`, price labels, history (20/page) and run orchestration/cost confirmation/B3 | `UI-17` |
| `crates/ui/src/canvas/nodes/media_nodes.rs` | Video node, audio node, frame analysis node and player controls | `UI-22` |
| `crates/ui/src/live_frame.rs` | Bounded RGBA8 frame conversion, window atlas eviction and view lifecycle | `UI-F` |
| `crates/ui/src/canvas/nodes/scene_nodes.rs` | Panorama, lighting and multi-angle offscreen preview and view capture | `UI-25a` |
| `crates/ui/src/canvas/nodes/truman_map.rs` | TrumanMap node cover, edit and export entry points | `UI-25b` |
| `crates/ui/src/document.rs` | Document parent module declarations and exports | `UI-1` |
| `crates/ui/src/document/panel.rs` | `DocumentPanel` (C1 rich text / C2 source / preview tri-state, 4 encodings, 400 ms autosave, C3/C8/C10/C11 conflicts and external changes, `openWithDialog`) | `UI-14` |
| `crates/ui/src/agent.rs` | AI assistant parent module declarations and exports | `UI-1` |
| `crates/ui/src/agent/transcript.rs` | `TranscriptModel` (row model, 8 KB Markdown block boundary splitting, per-frame refresh buffer, unhighlighted streaming tail + single `syntect` coloring on seal, `MessageScrollerState` 48 px tail follow + `with_bottom_fade`, background pre-parse `splice`, `rem_size` invalidation) | `UI-15a` |
| `crates/ui/src/agent/panel.rs` | `AgentPanel` shell, header (rename, sub-agent popover, node tool controls), goal bar, automation status bar, queue panel and plan review card | `UI-15b` |
| `crates/ui/src/agent/cards.rs` | Thinking card (`ShimmerText` + `MotionReveal`), tool call card (≤ 16 KB JSON / > 16 KB plain text), command card and full-output sheet, browser turn panel, patch approval card (`DiffState` folding), multi-field question card, plan checklist, sub-agent card | `UI-15b` |
| `crates/ui/src/agent/composer.rs` | AI composer (adjustable height, `@` three-source mention menu, `/` command and skill menu, attachments and long-paste-to-file, Enter queue / ⌘Enter steer, model and reasoning popover, context usage ring, ASR-ready voice entry) | `UI-15b` |
| `crates/ui/src/agent/history_and_auto.rs` | History conversation sheet (grouping, read-only legacy sessions, delete with last-session protection) and the automation three-view sheet | `UI-15b` |
| `crates/ui/src/settings.rs` | Settings parent module declarations and section dispatch | `UI-1` |
| `crates/ui/src/settings/shell_and_general.rs` | `SettingsShell`, appearance (D4 including `ui.fontScale` live preview), general (language/notifications/connections/shortcut recording/3-level node menu/default open with), personalization (`AGENTS.md` and local memory), developer, about | `UI-18` |
| `crates/ui/src/settings/models.rs` | Text model settings (D1–D3/D10–D12/D14–D16/D24/D27/D33/D37) and media model settings (D13/D17–D23/D25–D26/D28–D32/D35–D36, including balance, cost reminders and legacy `.ts` deletion) | `UI-19` |
| `crates/ui/src/settings/connectors.rs` | Connector settings (D5/D9 MCP table, quick/JSON/MCPB import, test connection, A2A teams, connector authorization approval cards) | `UI-20` |
| `crates/ui/src/settings/logs.rs` | Logs and diagnostics settings (D6–D8 `DataTable` background queries, row expansion, diagnostics bundle export and cancellation, `app.logging_unavailable` empty state) | `UI-21` |
| `crates/ui/src/settings/media_and_local_models.rs` | FFmpeg settings (detection, download channel and cancellation, path) and local model settings (ONNX Runtime / whisper.cpp status, download and import) | `UI-24` |
| `crates/ui/src/plugin_ui.rs` | Declarative `UiTree` validation and GPUI component rendering, `UiEvent` callbacks | `UI-23` |
| `crates/ui/locales/*.yml` | 21 bilingual `_version: 2` locale files split by area (`errors.yml`, `shell.yml`, `home.yml`, `projects.yml`, `command.yml`, `workspace.yml`, `file_tree.yml`, `canvas.yml`, `canvas_nodes.yml`, `document.yml`, `agent.yml`, `assets.yml`, `settings_general.yml`, `settings_models.yml`, `settings_connectors.yml`, `settings_logs.yml`, `media.yml`, `plugins.yml`, `local_models.yml`, `scene.yml`, `menu.yml`) | `UI-1` creates empty shells; each task fills its own files |
| `crates/ui/tests/*.rs` | Independent UI integration test file per task (named by task, no conflicts, all importing shared fixtures from `ui::bench_fixtures`, no `mod.rs`) | Each task creates its own |
| `crates/ui/examples/canvas_bench.rs` | Real-window benchmark for 1000 nodes + 3000 edges + 10% image nodes (supports `--bench` output of p50/p95/p99) | `UI-P` skeleton; `UI-11b` wires the real `CanvasPanel` |
| `crates/ui/examples/chat_bench.rs` | Real-window benchmark for a 1,000,000-character streaming session (6000 characters/second + thinking + 50 tool cards) (supports `--bench` output of frame time and key latency) | `UI-P` skeleton; `UI-15a` wires the real `TranscriptModel` |

## 5. Architecture and data flow sketch

```mermaid
flowchart LR
  app["app::AppHandle<br/>subscribe() / async methods"] --> pump["EventPump<br/>background tokio task"]
  pump -->|batch per frame and merge by object| state["AppState<br/>narrow foreground entity dispatch"]
  state --> pref["UiPreferences<br/>500ms coalescing + theme/rem sync"]
  state --> err["ErrorCenter<br/>5s dedup + notification/dialog"]
  state --> shell["AppShell / Route<br/>Home / Workspace / Settings"]
  state --> proj["CanvasProjection<br/>Arc::ptr_eq incremental + ReferenceIndex"]
  proj --> canvas["CanvasPanel<br/>controlled node-graph host + 256MiB thumbnail LRU"]
  state --> doc["DocumentPanel<br/>RichText / Editor / TextView"]
  state --> trans["TranscriptModel<br/>8KB splitting + MessageScroller"]
  trans --> agent["AgentPanel<br/>separate Composer entity not notified by streaming"]
  pref -->|Theme::update font_size| rem["window.rem_size() version bump<br/>invalidate line height and measurement caches"]
```

Data flow invariants:

- `EventPump` does not block the GPUI thread; when the event channel falls behind and returns `ResyncRequired`, it uniformly returns to `subscribe()` for the latest `AppSnapshot` and notifies open canvases, documents and agent sessions to resync.
- Canvas dragging, marquee selection and zooming keep transient previews inside `node-graph` with zero projections per frame in the host; after release a single `CanvasCommand` is submitted.
- Streaming conversation deltas refresh per frame, notifying only the tail rows of `TranscriptModel` through `remeasure_items`; `Composer` is a separate entity that is not notified during streaming, guaranteeing composer key latency ≤ 16.7 ms.

## 6. Tasks

### UI-1 Scaffolding, cross-module stub signatures and dependency locking

- **Purpose**　Fix in one pass the new workspace dependencies, the `crates/ui` library and executable targets, the startup order, all sibling module file stubs without `mod.rs`, the cross-wave `pub(crate)` dispatch signatures and all 21 locale file stubs, so that every later wave can proceed in parallel in independent files without conflicts.
- **Prerequisites**　[app task specification U1](app.md#u1-scaffolding-re-exports-and-public-contract) has merged (or this task creates stubs against existing signatures first and links as soon as `U1` merges). Read the window bootstrap in `library/theme/examples/gallery.rs` and `library/node-graph/examples/large_graph.rs`, and the startup arguments and default data directory logic in `master:apps/desktop/src/index.ts`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `Cargo.toml` | Modify | Append `rust-i18n = "4"` (reusing the locked `4.2.4`), `rfd = { version = "0.18", default-features = false, features = ["xdg-portal"] }` (`0.18.0` checked on 2026-12-08, MIT), `tokio = { version = "1", features = ["rt-multi-thread", "sync", "time"] }` (reusing the locked `1.54.1`) and `image = "0.25"` (reusing the locked `0.25.10`) to `[workspace.dependencies]` |
| `Cargo.lock` | Modify | After the dependencies are written to the manifest, run `cargo build -p ui` and let Cargo update the lock file; then verify with `--locked` |
| `crates/ui/Cargo.toml` | Modify | Declare `[lib] name = "ui" path = "src/ui.rs"` and `[[bin]] name = "openflow" path = "src/main.rs"`; depend on `app`, `logging`, `theme`, `node-graph`, `rich-text`, `gpui-kit` (workspace + `features = ["assets", "syntect"]`), `tokio`, `rust-i18n`, `rfd`, `serde`, `serde_json` and `image`; development dependencies `gpui-kit` (workspace + `features = ["test-support"]`), `app` (workspace + `features = ["test-support"]`) and `insta` |
| `crates/ui/src/main.rs` | Modify | Parse `CliArgs` and call `ui::run` |
| `crates/ui/src/ui.rs` | Create | Library root: `rust_i18n::i18n!("locales", fallback = "en")`, all module declarations, and the `run(CliArgs)` startup pipeline (calling the pre-declared stub in `shell::menu_and_window`) |
| `crates/ui/src/cli.rs` | Create | `CliArgs` parsing `--data-dir`, `--workspace`, `--log-level` and positional `openflow://` links |
| `crates/ui/src/{i18n,platform,perf,bench_fixtures,motion,plugin_ui,live_frame,state,shell,home,workspace,canvas,document,agent,settings}.rs`, `crates/ui/src/canvas/nodes.rs` and the submodule stub files | Create | Build all compilable sibling parent module and submodule stubs per §4 Final file tree (no `mod.rs` is allowed), pre-declaring cross-wave `pub(crate)` dispatch functions |
| `crates/ui/locales/*.yml` (21 files) | Create | Each contains only `_version: 2`, including `local_models.yml`, for tasks to fill independently |

- **Interface**

```rust
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CliArgs {
    pub data_dir: Option<PathBuf>,
    pub workspace: Option<PathBuf>,
    pub log_level: Option<String>,
    pub protocol_urls: Vec<String>,
}

impl CliArgs {
    pub fn parse_from<I, S>(iter: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>;
}

pub fn run(args: CliArgs) -> std::process::ExitCode;
```

Pre-declare the following cross-wave `pub(crate)` stubs in the corresponding parent module files (returning a degraded placeholder or no-op by default, filled in by their owning tasks, so later tasks never modify other tasks' files):
- `canvas::nodes::render_node_body(node_type: &str, vm: &NodeViewModel, zoom_tier: ZoomTier, ...)` (routes by type to `basic`, `generation`, `media_nodes`, `scene_nodes`, `truman_map`, `plugin_ui`);
- `settings::render_settings_section(section: SettingsSection, ...)` (routes by section to `shell_and_general`, `models`, `connectors`, `logs`, `media_and_local_models` and `home::plugins`);
- `shell::menu_and_window::{sync_keymap_and_menus, clamp_window_bounds, install_close_guard, enqueue_protocol_urls, drain_protocol_urls}`;
- `home::assets::render_sidebar_browser(...)` and `home::asset_viewer::open_video_viewer(...)`.

- **Steps**
  1. Append `tokio`, `rust-i18n`, `rfd` and `image` to `[workspace.dependencies]` in the root `Cargo.toml`, keeping the existing `gpui-kit` version unchanged.
  2. Update `crates/ui/Cargo.toml` to declare both `[lib]` and `[[bin]]`, enable `gpui-kit`'s `assets` (Lucide icons) and `syntect` (code block highlighting), and enable `gpui-kit` and `app`'s `test-support` under `[dev-dependencies]`.
  3. Write `crates/ui/src/cli.rs` to purely parse command-line arguments without touching the filesystem; invalid arguments return a readable error and exit code 2.
  4. Write `crates/ui/src/ui.rs` orchestrating startup in strict order: build the Tokio multi-thread runtime → construct `AppConfig::with_runtime(rt.handle().clone())` and `PlatformPorts` → `App::start` on Tokio → `gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(|cx| { gpui_kit::init(cx); theme::install(...); shell::menu_and_window::sync_keymap_and_menus(...); gpui_kit::open_window(...); })`; on window close, flush and exit through `App::shutdown`.
  5. Create every sibling parent module file and compilable submodule stub from the §4 final file tree (including the pre-declared `pub(crate)` dispatch entry points; `mod.rs` is strictly forbidden) and the 21 `_version: 2` locale stub files.
  6. Run `cargo tree -d` to confirm `gpui-pre` is not duplicated, and `cargo build -p ui` to pass.
- **Cautions and pitfalls**
  - Never add `gpui` or `gpui-pre` directly to `crates/ui/Cargo.toml`; `with_assets(gpui_kit::assets::Assets)` needs `gpui-kit`'s `assets` feature.
  - `gpui_kit::init(cx)` must be called before `theme::install(...)` and before any component construction; `open_window` mounts `Root` automatically, so do not wrap another `Root` manually inside the view.
  - Never call `rt.block_on(...)` on the GPUI main thread for long tasks; wait on the runtime only before `App::start` and while finishing up in `App::shutdown`.
- **Logging**　In `ui::run` log startup and exit with `logging::info!(has_workspace_arg, protocol_url_count, "ui startup")`; never log the complete `--data-dir` or `--workspace` path or the raw `openflow://` URL.
- **i18n**　Only create the 21 `_version: 2` locale file shells; CLI argument errors print standard English phrases before logging and localization initialization.
- **Tests**　Create `crates/ui/tests/cli.rs` testing valid arguments, repeated flags, unknown flags, `openflow://` link collection and empty-argument defaults.
- **Completion conditions**　`cargo build -p ui`, `cargo test -p ui --test cli` and `cargo tree -d -p ui` (confirming no duplicate GPUI packages) all pass; `cargo metadata --locked --no-deps --format-version 1` shows `ui`'s direct workspace dependencies are only `app`, `logging`, `theme`, `node-graph` and `rich-text`.

---

### UI-2 i18n foundation and error/stage mapping

- **Purpose**　Establish `rust-i18n` language switching, `AppError` stable error code mapping, `StageCode` stage code mapping and `theme` handoff entries, ensuring that every visible string, error and progress bar in the application is neither hardcoded nor missing.
- **Prerequisites**　`UI-1`; read [ui specification › Localization](../modules/ui.md#localization), [app specification › Events and errors](../modules/app.md#events-and-errors), [theme task specification › UI localization handoff](theme.md) and the "Events and errors" sections of each delivered business module (`types`, `workspace`, `canvas`, `providers`, `agent`, `connectors`, `logging`); use `git show master:packages/i18n/src/locales/{en,zhCn}.json` to check the reused legacy keys.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/i18n.rs` | Modify | Fill in locale resolution, switching, `LocalizedError`, `localize_error`, `localize_stage` and `localize_palette_error` |
| `crates/ui/locales/errors.yml` | Modify | Write stable error codes `error.<code>` for all delivered modules, all stage codes `task.stage.<code>`, `theme.*` and the `workspace`/`canvas` handoff entries |
| `crates/ui/tests/i18n.rs` | Create | Scan all `locales/*.yml` and the stable codes of all module documents, verifying key completeness, placeholder consistency, absence of `...` and absence of Chinese in English resources |

- **Interface**

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalePreference {
    System,
    En,
    ZhCn,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalizedError {
    pub message: String,
    pub error_id: String,
    pub code: String,
    pub external_quote: Option<String>,
    pub retryable: bool,
}

pub fn apply_locale(preference: LocalePreference, system_locale: Option<&str>) -> &'static str;
pub fn localize_error(error: &app::AppError) -> LocalizedError;
pub fn localize_stage(stage: &app::StageCode) -> String;
pub fn localize_palette_error(error: &theme::PaletteError) -> String;
```

- **Steps**
  1. Implement the bidirectional mapping between `LocalePreference` and the `ui.language` setting string (`"system"` / `"en"` / `"zh-CN"`, also accepting the legacy `"zhCn"`/`"zh-cn"`), and call `rust_i18n::set_locale`.
  2. Implement `localize_error`: build the lookup with `format!("error.{}", error.code().as_str())`, substitute `%{name}` placeholders with `ParamValue::{Text, Integer, Bool}` from `error.params()`; fall back to `error.unknown` (including the code) when the key is missing and log one `logging::warn!` per missing code; place `error.external_message()` into `external_quote` for the view to render as a secondary quotation, never replacing the main message.
  3. Implement `localize_stage`: map `task.stage.<code>`, falling back to an empty string with one `warn` when missing.
  4. Implement `localize_palette_error`: map `theme::PaletteError` to `theme.palette_error.*` keys (`parse`, `too_large`, `reserved_id`, `missing_token`, `invalid_color`, `contrast`, `contrast_item`).
  5. Fill in all stable code entries in `crates/ui/locales/errors.yml`, including: `workspace.*` (24), `canvas.*` (19), `app.*` (including `app.last_session`, `app.stale_cursor`, `app.invalid_search_query`, `app.replace_mismatch`, `app.document_too_large` and every item in the `app.md` error table), `providers.*` (13 error codes and 4 stage codes), `agent.*` (33), `connectors.*` (39), `theme.palette.*` / `theme.style.*` / `theme.appearance.*`, the `workspace`/`canvas` handoff keys, and all `task.stage.*`.
- **Cautions and pitfalls**
  - The placeholder syntax of `rust-i18n` `_version: 2` is `%{name}` (not the legacy `{0}`); verify the real key names of `AppError::params()` and do not misspell them.
  - `external_message` is untrusted remote text: never write it to logs, and render it in a secondary quotation style in the UI.
  - Three consecutive periods `...` are strictly forbidden; always use a single ellipsis `…`.
- **Logging**　When an error code or stage code is not mapped, log `logging::warn!(code = %code, "missing i18n key")` the first time each unique code is seen (deduplicate with `Mutex<HashSet<String>>` to prevent flooding).
- **i18n**　Write all error codes, stage codes and handoff keys in `crates/ui/locales/errors.yml`; the new critical `app.*` error codes and all stage codes follow (the remaining `workspace.*`/`canvas.*` reuse the table in [ui specification › Localization](../modules/ui.md#localization), and `providers.*`/`agent.*`/`connectors.*` are checked item by item against the "Events and errors" section of the corresponding module document):

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `error.unknown` | An unexpected error occurred (%{code}). | 发生了未知错误（%{code}）。 | 操作失败，请重试 |
| `error.app.last_session` | Cannot delete the only session in this project. | 无法删除项目中唯一的会话。 | 移除历史对话失败 |
| `error.app.stale_cursor` | Results changed. Please search again. | 列表已变化，请重新搜索。 | — |
| `error.app.invalid_search_query` | Search query cannot be empty. | 搜索文本不能为空。 | — |
| `error.app.replace_mismatch` | This file changed or cannot be replaced. Search again. | 文件内容已变化或不支持替换，请重新搜索。 | 磁盘内容已变化，请重新搜索 |
| `error.app.document_too_large` | Personalization document cannot exceed 20,000 characters. | 个性化文档不能超过 20,000 个字符。 | 个性化文档不能超过 {0} 个字符 |
| `task.stage.providers.submitting` | Submitting request… | 正在提交请求… | — |
| `task.stage.providers.polling` | Generating… | 正在生成… | — |
| `task.stage.providers.downloading` | Downloading result… | 正在下载结果… | — |
| `task.stage.providers.checkpoint_unsaved` | Saving recovery checkpoint… | 正在保存恢复检查点… | — |
| `task.stage.local_models.downloading` | Downloading local model… | 正在下载本地模型… | 正在下载 |
| `task.stage.app.text_search` | Searching workspace… | 正在搜索磁盘文件… | 正在搜索磁盘文件… |
| `task.stage.app.text_replace` | Replacing text… | 正在替换文件… | — |
| `task.stage.app.canvas_run` | Running canvas… | 正在运行画布… | — |
| `task.stage.app.asset_import` | Importing assets… | 正在导入素材… | — |
| `task.stage.app.project_export` | Exporting project… | 正在导出项目包… | — |
| `task.stage.app.model_discovery` | Fetching model list… | 正在获取模型列表… | — |
| `task.stage.app.media_balance` | Refreshing balance… | 正在查询余额… | — |
| `task.stage.app.media_quote` | Estimating cost… | 正在估价… | 正在估价… |

- **Tests**　`crates/ui/tests/i18n.rs`: assert that the `en` and `zh-CN` key sets are exactly equal, the `%{...}` placeholder sets of each key are equal, no `...` remains and `en` translations contain no CJK characters; parse the stable error codes in `docs/migration/modules/{workspace,canvas,app,providers,agent,connectors}.md` and assert they all exist in `errors.yml`; test `localize_error` parameter substitution, `external_quote` passthrough, unknown code fallback and deduplication.
- **Completion conditions**　`cargo test -p ui --test i18n --locked` is fully green.

---

### UI-3 Platform port implementation

- **Purpose**　Implement the five `app::PlatformPorts` ports (`Dialogs`, `FileManager`, `UrlOpener`, `Notifications`, `ClipboardAccess`) so that `app` can call dialogs, the file manager, the browser, notifications and the clipboard without depending on GPUI or system UI libraries.
- **Prerequisites**　`UI-1`, `UI-2` (localized `ConfirmationRequest` and `Notification` codes); read the five port traits in `crates/app/src/contracts.rs` and `master:apps/desktop/src/{saveFile.ts,windowsNotification.ts}`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/platform.rs` | Modify | Implement `DesktopDialogs`, `DesktopFileManager`, `DesktopUrlOpener`, `DesktopNotifications`, `DesktopClipboard` and `build_platform_ports` |
| `crates/ui/tests/platform.rs` | Create | Test confirmation bridge cancel/approve, serial mutual exclusion of a single save dialog at a time, notification routing by focus and settings, and clipboard read/write |

- **Interface**

```rust
pub struct UiPortBridge { }

impl UiPortBridge {
    pub fn new() -> (Self, PlatformPortReceiver);
    pub fn set_window_focused(&self, focused: bool);
    pub fn set_notifications_enabled(&self, enabled: bool);
}

pub fn build_platform_ports(bridge: Arc<UiPortBridge>) -> app::PlatformPorts;
```

- **Steps**
  1. `DesktopDialogs`: `select_directory`, `select_file` and `select_save_file` call `rfd::AsyncFileDialog` (without blocking GPUI or Tokio workers); `select_save_file` uses an asynchronous mutex so only one save dialog is open at a time, returns `Ok(None)` on cancel and `SaveTarget::new(path)` when selected; `confirm(req)` dispatches an `AlertDialog` request to the foreground window through the `UiPortBridge` channel (naming the object and the verb, with no "agree to all"), waits for a `oneshot` boolean result, and returns `false` when the window closes or the channel disconnects.
  2. `DesktopFileManager::reveal`: on macOS run `open -R <path>`, on Windows run `explorer /select,<path>`, on Linux open the parent directory with `xdg-open <parent>`; a non-zero exit maps to an `app.io` error.
  3. `DesktopUrlOpener::open`: dispatch to the GPUI foreground `cx.open_url(&url)` through `UiPortBridge`; return `app.port_unavailable` when the window is unavailable.
  4. `DesktopNotifications::notify`: read the focus flag and the `general.agentNotificationsEnabled` switch; when the window is focused dispatch to GPUI Kit `push_notification`, when unfocused and the switch is on trigger a system notification, and when the switch is off ignore silently.
  5. `DesktopClipboard::{read_text, write_text}`: dispatch to the GPUI foreground `cx.read_from_clipboard()` / `cx.write_to_clipboard(ClipboardItem::new_string(text))` through `UiPortBridge`.
- **Cautions and pitfalls**
  - Some `rfd` dialogs on macOS must be called on the main thread; if the asynchronous interface is used, verify on real macOS hardware that no AppKit assertion is triggered off the main thread, and if necessary post through `UiPortBridge` to a GPUI main-thread window context.
  - `confirm` must never default to `true`; any channel cancellation or drop must return `false`.
- **Logging**　Log `logging::debug!(port = "dialogs.save", outcome = "cancelled" | "selected")` at port call boundaries; on failure do not log `error` again before returning `AppError`, and do not log file paths, URLs or clipboard content.
- **i18n**　Reuse the `errors.yml` keys from `UI-2` to render `ConfirmationRequest::code()` and `Notification::code()`; this task adds no separate `.yml` entries.
- **Tests**　`crates/ui/tests/platform.rs`: use a headless `TestAppContext` to verify that `confirm` returns `false` on approval/cancel/window close, that `DesktopUrlOpener` forwards to `cx.opened_url()`, that `DesktopClipboard` round-trips with `cx.read_from_clipboard()`, the three `Notifications` branches (focused/unfocused/disabled) and the serial mutual exclusion of concurrent `select_save_file`.
- **Completion conditions**　`cargo test -p ui --test platform --locked` is fully green.

---

### UI-4 App state bridge, preferences and error center

- **Purpose**　Establish `AppState` (the sole subscriber of `AppHandle`, coalescing and dispatching events per frame), `UiPreferences` (500 ms coalesced settings commits, conflict replay, synchronized theme/scale/language) and `ErrorCenter` (5-second deduplication by code and object, with notification/dialog tiers), providing a narrow-grained state source for all views.
- **Prerequisites**　`UI-1`, `UI-2`, `UI-3`; [app U2](app.md#u2-synchronous-pending-reads-and-progress-event-coalescing) is needed before merging (until then, develop against the `U1` stubs and the `U9` fakes). Read `master:apps/web/src/stores/settings.ts` to check all legacy settings key names and defaults.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/state/app_state.rs` | Modify | `AppState`, `EventPump`, per-frame event coalescing, `ResyncRequired` re-fetch, project and task snapshots and local model/ASR readiness accessors |
| `crates/ui/src/state/preferences.rs` | Modify | `UiPreferences`, `WorkspaceLayoutState`, `WindowGeometryState`, nested `settings.*` reads and writes, theme and `ui.fontScale` (14 px baseline) synchronization, `rem_size` invalidation broadcasting |
| `crates/ui/src/state/errors.rs` | Modify | `ErrorCenter`, `ErrorBannerItem`, 5-second merged counting, recoverable action enum |
| `crates/ui/tests/app_state.rs` | Create | Subscription, same-frame event coalescing, `ResyncRequired` recovery, nested `settings.*` read/write and preference conflict replay with `legacy-settings.json`, 5-second error deduplication, `ui.fontScale` (14 px baseline) preserved across theme switches with an incremented `rem_revision` |

- **Interface**

```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalModelSummary {
    Disabled,
    Idle,
    Running,
    Downloading { percent: u8 },
}

#[derive(Clone, Debug)]
pub enum AppStateEvent {
    SnapshotReplaced,
    ProjectChanged,
    ProjectsListChanged,
    CanvasChanged { canvas: app::CanvasId, change: app::CanvasChange },
    CanvasSaveStateChanged { canvas: app::CanvasId },
    DocumentChanged { document: app::DocumentId },
    NodeRunBatchUpdated { canvas: app::CanvasId, nodes: Vec<app::NodeId> },
    TasksUpdated,
    PendingInteractionsUpdated,
    ExternalChange { path: app::WorkspacePath, change: Option<app::ExternalFileChange> },
    CapabilitiesChanged,
    LocalModelsChanged,
}

pub struct AppState { }
impl AppState {
    pub fn new(handle: app::AppHandle, cx: &mut gpui_kit::Context<Self>) -> Self;
    pub fn handle(&self) -> &app::AppHandle;
    pub fn snapshot(&self) -> &app::AppSnapshot;
    pub fn local_model_status(&self) -> &LocalModelSummary;
    pub fn is_asr_ready(&self) -> bool;
    pub fn resync(&mut self, cx: &mut gpui_kit::Context<Self>);
}

pub struct UiPreferences { }
impl UiPreferences {
    pub fn new(handle: app::AppHandle, cx: &mut gpui_kit::Context<Self>) -> Self;
    pub fn font_scale(&self) -> u16;
    pub fn set_font_scale(&mut self, scale: u16, cx: &mut gpui_kit::Context<Self>);
    pub fn theme_preference(&self) -> &theme::ThemePreference;
    pub fn set_theme_preference(&mut self, pref: theme::ThemePreference, system: Option<theme::ResolvedMode>, cx: &mut gpui_kit::Context<Self>);
    pub fn locale(&self) -> crate::i18n::LocalePreference;
    pub fn set_locale(&mut self, locale: crate::i18n::LocalePreference, cx: &mut gpui_kit::Context<Self>);
    pub fn rem_revision(&self) -> u64;
}

pub struct ErrorCenter { }
impl ErrorCenter {
    pub fn push(&mut self, scope: String, error: app::AppError, action: Option<ErrorRecoveryAction>, cx: &mut gpui_kit::Context<Self>);
}
```

- **Steps**
  1. `AppState::new` calls `handle.subscribe()` to store the initial `AppSnapshot`, and runs `EventPump` in a background task consuming `AppEvents::next()`: push received events into a bounded lock-free/mutex queue and wake the foreground flush only when the queue changes from empty to non-empty, ensuring that multiple `NodeRunChanged` or `TaskChanged` events for the same canvas within one frame coalesce into a single notification, emitting only narrow events with `cx.emit` instead of a global repaint. Expose `local_model_status()` (default `LocalModelSummary::Disabled`, updated with tasks and runtime state after wave 5 integrates `local-models`, broadcasting `LocalModelsChanged`) and `is_asr_ready()`, so the home sidebar footer and the AI composer microphone button can subscribe reactively without cross-task file edits.
  2. On `AppEventDelivery::ResyncRequired`, record a `debug` count and call `handle.subscribe()` again, replace the complete `AppSnapshot` and emit `AppStateEvent::SnapshotReplaced`; at the same time, for `QuestionChanged` / `ApprovalChanged`, call `handle.pending_question` / `handle.pending_approval` for O(1) synchronous reads to update the pending tables.
  3. `UiPreferences` reads all legacy `master` keys from under the nested `"settings"` object of `handle.settings()` (`["settings", "ui", "language"]`, `["settings", "ui", "theme"]`, `["settings", "ui", "primaryColor"]`, `["settings", "ui", "fontScale"]`, `["settings", "ui", "startupAnimation"]`, `["settings", "general", ...]`, `["settings", "documentExtensions"]`, `["settings", "personalization", "memoryEnabled"]`, `["settings", "agentNodeTools"]`, `["settings", "agentSystemPrompt"]`, all kept compatible as-is with `crates/workspace/tests/fixtures/legacy-settings.json` and `master:apps/web/src/stores/settings.ts`) and the new `["settings", "ui", ...]` keys (`theme_style`, `theme_palette`, `window`, `workspace_layouts`, `projects`, `home`, `document`, `developer_unlocked`); preserve unknown keys at any level; writes are coalesced by a 500 ms trailing debounce into multiple `SettingsPatch::with_path(vec!["settings".into(), ...], value)` calls to `handle.update_settings`, and if `app.conflict` is returned, re-read the latest settings and revision and replay the local patches not yet on disk (at most 3 retries, pushing failures into `ErrorCenter`).
  4. When `UiPreferences` changes the theme, call `theme::install(resolved, cx)` first, then **immediately** call `gpui_kit::component::Theme::update(cx, |t| t.font_size = gpui_kit::px(resolved.style.font.size_md.as_f32() * f32::from(scale) / 100.0))` with the current `ui.fontScale` (clamped to 85–125, 5-step increments, 100% baseline taken from `resolved.style.font.size_md`, which is `14.0 px`) to prevent `theme::install` from resetting the font size back to `14 px`; when only `ui.fontScale` changes, call the same `Theme::update` and increment `rem_revision`, notifying cached views affected by `window.rem_size()` to recompute.
  5. `ErrorCenter` deduplicates and accumulates `count` within a 5-second window keyed by `(error.code(), scope)`; `workspace.settings_corrupt` and `workspace.project_in_use` are classified as blocking dialogs, and other recoverable errors go to the notification queue.
- **Cautions and pitfalls**
  - Never modify `Theme::global_mut(cx)`; always go through `theme::install` or `Theme::update`.
  - `SettingsStore::set_if` treats `.` in a single-segment key as a literal character, so all nested user settings must use `SettingsPatch::with_path` (not single-segment keys containing dots), otherwise they cannot interoperate with `master`'s `legacy-settings.json`.
  - A `None` returned by the subscription means `app` has shut down; exit `EventPump` instead of reconnecting in a dead loop.
  - `ui.workspace_layouts` is stored per project directory and keeps at most 20 entries (LRU eviction by recent use), preventing unbounded growth of the settings file.
- **Logging**　`logging::debug!(resync_count, "app state resynced")`, `logging::warn!(error.code = %err.code(), error.id = %err.id(), "ui error surfaced")`; do not log paths or secrets from setting values.
- **i18n**　Reuse `errors.yml`; the generic action button copy of `ErrorCenter` (retry / reload / save as / open settings / close) is provided by `shell.yml` in `UI-5`.
- **Tests**　`crates/ui/tests/app_state.rs`: use `TestAppHarness` to verify that 100 `TaskChanged` events in the same frame trigger only one `TasksUpdated`, that the snapshot fully recovers after a simulated `ResyncRequired`, that loading the `legacy-settings.json` structure round-trips nested `settings.*` keys, that path patches replay automatically under an `app.conflict` conflict while preserving unknown keys, that same-code errors within 5 seconds are merged and counted, that `set_font_scale(125)` makes `cx.theme().font_size == px(17.5)` (`14.0 * 1.25`) and that `px(17.5)` is retained after a subsequent `set_theme_preference` style/light-dark switch with an incremented `rem_revision`.
- **Completion conditions**　`cargo test -p ui --test app_state --locked` is fully green.

---

### UI-P Performance fixtures, workload counters and dual benchmark skeleton

- **Purpose**　Put in place in wave 1 the deterministic performance fixture generator, CI-assertable workload counters and the `canvas_bench` / `chat_bench` real-window benchmark frameworks, so later canvas and conversation tasks can continuously measure against budgets from the day they start.
- **Prerequisites**　`UI-1`, [app U9](app.md#u9-ui-test-support); read `library/node-graph/examples/large_graph.rs` and reuse its `--bench` timing and statistics output format.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/perf.rs` | Modify | `WorkloadCounters` (atomic counts + snapshot diff), `FrameTimer` (ring buffer + p50/p95/p99 millisecond statistics), `BudgetResult` |
| `crates/ui/src/bench_fixtures.rs` | Modify | `build_dense_canvas_fixture(1000, 3000, 0.10)` (including long edges spanning the whole graph, nodes cross-referencing each other through `data.referenceOrder`, 10% image nodes, groups), `build_million_char_session_fixture()` (including one 300,000-character reply, 100,000 characters of thinking, 50 tool cards with large parameters/long output and a 6000 characters/second streaming script), and the `open_test_window` helper (no `mod.rs`, imported by both `tests/` and `examples/`) |
| `crates/ui/examples/canvas_bench.rs` | Create | Real-window benchmark skeleton: parse `--nodes`, `--edges`, `--frames` and `--bench`, first hosting a placeholder viewport to validate the window and timing loop (`UI-11b` switches it to the real `CanvasPanel`) |
| `crates/ui/examples/chat_bench.rs` | Create | Real-window benchmark skeleton: parse `--chars`, `--rate`, `--frames` and `--bench`, validating streaming timing and key-to-paint statistics (`UI-15a` switches it to the real `TranscriptModel` + separate input entity) |
| `crates/ui/tests/perf_fixtures.rs` | Create | Verify fixture scale, reference graph connectivity, the total character count of the million-character fixture and the `FrameTimer` percentile algorithm |

- **Interface**

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkloadSnapshot {
    pub node_view_models_rebuilt: u64,
    pub graph_data_replaces: u64,
    pub reference_index_rebuilds: u64,
    pub projection_runs: u64,
    pub transcript_rows_remeasured: u64,
    pub transcript_flushes: u64,
    pub composer_notifies: u64,
}

pub struct WorkloadCounters { }
impl WorkloadCounters {
    pub fn new() -> Self;
    pub fn snapshot(&self) -> WorkloadSnapshot;
    pub fn diff(&self, since: WorkloadSnapshot) -> WorkloadSnapshot;
}

pub struct FramePercentiles {
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
}
```

- **Steps**
  1. In `crates/ui/src/perf.rs` implement the lock-free workload counters with `AtomicU64` (`Ordering::Relaxed`) and `FrameTimer`, supporting the p50 / p95 / p99 / max millisecond values from consecutive frame durations.
  2. In `crates/ui/src/bench_fixtures.rs` implement the deterministic pseudo-random (fixed seed) `build_dense_canvas_fixture`: generate 1000 nodes (100 image nodes pointing to legally generated temporary PNGs, the rest text/generation/group nodes) and 3000 edges (including 20% long edges spanning the whole graph and fan-in references through `data.referenceOrder`), guaranteed acyclic and openable directly when written to a temporary project.
  3. Implement `build_million_char_session_fixture`: generate a `SessionSnapshot` with a cumulative ≥ 1_000_000 Unicode characters (one 300,000-character Markdown reply with multiple code blocks, one 100,000-character thinking block, 50 tool cards with > 16 KB JSON parameters and long command output), and provide a `ScriptedTextProvider` script builder that pushes deltas at 6000 characters/second.
  4. Build the `canvas_bench.rs` and `chat_bench.rs` command-line arguments and JSON/table report output following `library/node-graph/examples/large_graph.rs`'s `--bench` mode (the exit code is non-zero when `--check-budget` exceeds the budget).
- **Cautions and pitfalls**
  - Fixture generators must use deterministic seeds and must not depend on system randomness or the current time, so CI reproduces them.
  - `WorkloadCounters` only does integer increments and does not allocate memory or take mutexes on hot paths.
- **Logging**　When `FrameTimer` exceeds 16.7 ms for 30 consecutive frames, emit one `logging::warn!(p95_ms, "frame budget exceeded")`; per-frame diagnostics are `trace` only.
- **i18n**　No i18n (the performance counters and benchmark CLI target developers and CI and do not enter the application UI).
- **Tests**　`crates/ui/tests/perf_fixtures.rs`: verify the 1000-node fixture's node count/edge count/image ratio/acyclicity, the million-character fixture's total character count ≥ 1_000_000, `WorkloadCounters::diff` precision and `FrameTimer` percentile computation.
- **Completion conditions**　`cargo test -p ui --test perf_fixtures --locked` is fully green; `cargo build -p ui --examples --locked` compiles.

---

### UI-5 Home shell, routing, motion policy and global shortcut framework

- **Purpose**　Build the top-level `AppShell` (single `Route` routing, global shortcut bindings, focus management, Escape overlay stack, `ErrorCenter` notification and blocking dialog mounting, `UiPortBridge` consumption), the unified motion policy `motion.rs` and the home sidebar `HomeShell`, providing a stable shell, material layer and motion foundation for every feature page.
- **Prerequisites**　`UI-2`, `UI-3`, `UI-4`; read `master:apps/web/src/pages/home/index.vue`, `library/theme/examples/gallery.rs` (window appearance and material tokens) and the `gpui_kit::base::motion` exports. Compare against prototype frames: A1 dark `34:14089` / light `39:20028` (sidebar structure).
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/motion.rs` | Modify | `MotionPolicy` (reads `cx.reduce_motion()`), `MotionDuration` (`Fast = 100 ms` / `Normal = 180 ms` / `Emphasis = 260 ms`), standard `Easing` and unified construction helpers for `Presence`/`MotionReveal`/`Keyframes`/`Stagger`/`Transition` |
| `crates/ui/src/shell/root.rs` | Modify | `Route`, `SettingsSection`, `AppShell`, `HomeShell`, global `actions!` definitions, window appearance observation, sidebar 240↔72 px `Transition`, capability degradation status icon and `ErrorCenter` overlay consumption |
| `crates/ui/locales/shell.yml` | Modify | Home sidebar, generic actions, error recovery buttons and capability degradation entries |
| `crates/ui/tests/shell_routing.rs` | Create | Route switching and state retention, sidebar 240/72 px collapse and automatic collapse at ≤ 900 px, ⌘, entering/leaving settings, Escape returning focus, notifications and blocking dialogs, `MotionPolicy::reduced_motion` degradation and single-frame theme switching |

- **Interface**

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionDuration {
    Fast,
    Normal,
    Emphasis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionPolicy {
    pub reduced_motion: bool,
}

impl MotionPolicy {
    pub fn from_app(cx: &gpui_kit::App) -> Self;
    pub fn duration(&self, tier: MotionDuration) -> std::time::Duration;
    pub fn allows_ambient(&self) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    General,
    TextModels,
    MediaModels,
    Appearance,
    Personalization,
    Connectors,
    Plugins,
    Developer,
    Logs,
    About,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    Home,
    Projects,
    Assets,
    Plugins,
    TrumanMap,
    Workspace,
    Settings(SettingsSection),
}

pub struct AppShell { }
impl AppShell {
    pub fn new(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        errors: gpui_kit::Entity<crate::state::ErrorCenter>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
    pub fn navigate(&mut self, route: Route, cx: &mut gpui_kit::Context<Self>);
    pub fn current_route(&self) -> Route;
}
```

- **Steps**
  1. In `crates/ui/src/motion.rs` implement `MotionPolicy` and wrappers for all motion primitives: define the three duration tiers per [ui specification › Visual and interaction experience](../modules/ui.md#visual-and-interaction-experience) (`Fast = 100 ms` / `Normal = 180 ms` / `Emphasis = 260 ms`), the standard easing (`Easing::EaseOut` for enter / `Easing::EaseIn` for exit / `Easing::EaseInOut` for layout transitions, or `Easing::CubicBezier`), and wrap `Presence`, `MotionReveal::new(id, progress, child)` (driven by `Transition`/`Presence` with a normalized `progress: f32`), `Keyframes`, `Stagger` and `Transition`; `MotionPolicy::from_app(cx)` reads `cx.reduce_motion()` directly (automatically synchronized to the system reduce motion setting by `gpui_kit::init(cx)` and deterministic under the test scheduler), and when `reduced_motion == true` durations are zero and `allows_ambient() == false`; tests switch `MotionPolicy` and all Kit motion primitives through `gpui_kit::base::set_reduce_motion_preference` or `cx.set_reduce_motion(true)`.
  2. Define global GPUI `actions!` (`OpenCommandPalette`, `OpenSettings`, `NewProject`, `OpenProject`, `CloseTab`, `ReopenClosedTab`, `NextTab`, `PrevTab`, `ToggleLeftSidebar`, `ToggleAgentPanel`, `ToggleSplitMode`) and `bind_global_keys(cx)`, registering `key_context("AppShell")` and `on_action` handlers in `AppShell::new`.
  3. Implement startup route decisions: if `AppSnapshot::project()` has an opened project, enter `Route::Workspace`; otherwise if `list_projects` is empty, enter `Route::Projects` (showing A5 welcome); if there are recent projects, enter `Route::Home`. When entering `Settings`, remember the predecessor route and restore it on "Back"; entering settings again returns to the last visited `SettingsSection`.
  4. Build `HomeShell`: use `h_flex().items_stretch().size_full()` combining the `Sidebar` and the main content area `div().flex_1().min_w_0().min_h_0()`. The sidebar is 240 px wide; clicking the collapse button collapses it to 72 px through a `Transition` (180 ms `Easing::EaseOut`, instant when `reduced_motion`); the window auto-collapses when it is ≤ 900 px wide; switching navigation items scrolls the main content container back to the top.
  5. Implement the sidebar's 4 sections per the prototype: top Openflow logo + search `Button` (clicking/focusing triggers `OpenCommandPalette`); 5 navigation items (Home, Projects with count, Assets with count, Plugins, Previs — no "Explore" item and no left vertical bar for the selected state); "Recent" with at most 5 projects (the current project annotated with running/needs-check status dots); the footer "Local workspace · Local model status" (reactively reading `AppState::local_model_status()`, without needing wave 5 to modify this file) and the settings gear `Button`.
  6. Observe system appearance changes through `window.observe_window_appearance`, and under `AppearanceMode::System` immediately pass the real `ResolvedMode` to `UiPreferences` and repaint in a single frame through `theme::install` (no whole-window color fade transition).
  7. Subscribe to `ErrorCenter` and `UiPortBridge`: recoverable errors are shown with `window.push_notification` as notifications with action buttons; blocking errors and `Dialogs::confirm` are shown through `window.open_alert_dialog` (layering `Presence`, `colors.surface.scrim` and `AppTheme::shadow(Elevation::Popover)`, where Tactile already includes `top_highlight()`) (naming the object and verb); capability degradation (`unavailable_capabilities`) shows a warning button in the footer/status bar listing all degradation reasons.
- **Cautions and pitfalls**
  - The top-level row of `HomeShell` must explicitly add `.items_stretch()`, otherwise tall content columns are vertically centered by `h_flex()` by default and the top bar gets clipped.
  - The search entry is an in-app command: implement it with `Button` and set `.id("sidebar-search").test_support()`; all navigation items use `SidebarMenuItem`'s surface selected state.
  - All motion must be driven by `motion.rs` with zero repaint when idle; route switches do not destroy the lightweight scroll/filter state of other pages, which is kept in in-process state maps.
- **Logging**　Log route switches with `logging::debug!(from = ?prev, to = ?next, "route changed")`, without project paths.
- **i18n**　Fill in `crates/ui/locales/shell.yml`:

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `shell.sidebar.search` | Search projects, assets, commands | 搜索项目、素材、命令 | — |
| `shell.sidebar.home` | Home | 首页 | 首页 |
| `shell.sidebar.projects` | Projects | 项目 | 项目 |
| `shell.sidebar.assets` | Assets | 素材库 | 素材库 |
| `shell.sidebar.plugins` | Plugins | 插件 | 插件 |
| `shell.sidebar.truman_map` | Previs | 白模预演 | 白模预演 |
| `shell.sidebar.recent` | Recent | 最近打开 | — |
| `shell.sidebar.local_workspace` | Local workspace | 本地工作区 | — |
| `shell.sidebar.local_model_disabled` | Local model · Off | 本地模型 · 未启用 | — |
| `shell.sidebar.collapse` | Collapse sidebar | 收起侧栏 | 收起侧栏 |
| `shell.sidebar.expand` | Expand sidebar | 展开侧栏 | 展开侧栏 |
| `shell.sidebar.settings` | Settings | 设置 | 设置 |
| `shell.action.retry` | Retry | 重试 | 重试 |
| `shell.action.reload` | Reload | 重新载入 | 重新载入 |
| `shell.action.save_copy` | Save copy… | 保存副本… | 另存副本 |
| `shell.action.open_settings` | Open settings | 打开设置 | — |
| `shell.action.cancel` | Cancel | 取消 | 取消 |
| `shell.action.close` | Close | 关闭 | 关闭 |
| `shell.action.undo` | Undo | 撤销 | 撤销 |
| `shell.degraded.title` | Limited capabilities | 部分能力不可用 | — |

- **Tests**　`crates/ui/tests/shell_routing.rs`: use `#[gpui_kit::test]` + `TestWindowExt` to click each sidebar navigation item and verify routing and the selected state, verify there is no "Explore" item, call `simulate_window_resize` to shrink to `840x600` and assert the sidebar auto-collapses, press `secondary-,` to enter settings and click "Back" to restore the previous route, and verify that the `ErrorCenter` blocking dialog closes on Escape and returns focus to the triggering control.
- **Completion conditions**　`cargo test -p ui --test shell_routing --locked` is fully green; check the sidebar's light and dark visuals against A1 dark `34:14089` / light `39:20028`.

---

### UI-6 Home page (A1) and blockout previs home entry

- **Purpose**　Implement home page A1 (greeting, creation input, 10 rotating placeholder phrases, attachment rules, 4 quick-start cards, 3 continue-creating cards, task queue, Agent activity, tip cards) and the blockout previs home form entry, so that users can start creating from a single description as soon as they open the app and keep an overview of in-flight tasks.
- **Prerequisites**　`UI-5`; real covers and snapshots depend on [app U2](app.md#u2-synchronous-pending-reads-and-progress-event-coalescing) and [app U6](app.md#u6-project-overview-rename-export-and-canvas-arrangement) (develop against `U1`/`U9` fakes until merged). Read `master:apps/web/src/pages/home/pages/home/index.vue` and `master:apps/web/src/pages/home/pages/trumanMap/*`. Compare against prototype frames: A1 dark `34:14089` / light `39:20028`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/home/home.rs` | Modify | `HomeView` (all A1 regions) and `TrumanMapHomeView` (blockout previs home form and scene list) |
| `crates/ui/locales/home.yml` | Modify | A1 greeting, 10 placeholder phrases, sample prompts, 4 quick-start cards, task queue, Agent activity, tip cards and blockout previs entries |
| `crates/ui/tests/home_view.rs` | Create | Creation input's 3 project choices, attachment limits and text restore, quick-start prefill, task queue cancel, Agent activity filtering and navigation, tip card close persistence |

- **Interface**

```rust
pub struct HomeView { }
impl HomeView {
    pub fn new(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
}

pub struct TrumanMapHomeView { }
impl TrumanMapHomeView {
    pub fn new(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
}
```

- **Steps**
  1. Implement the local-time greeting tiers (morning / afternoon / evening), subtitle and the "⌘K command palette" `Button`. When the home page is shown for the first time with `ui.startupAnimation == true` and `MotionPolicy::reduced_motion == false`, use `motion.rs`'s `Stagger` (30 ms interval) + `Presence` for a non-blocking staggered entrance of the greeting, creation input, quick start and continue creating with a total duration ≤ 260 ms, **without delaying first interactivity or composer focus**; skip it when the setting is off or reduce motion is on.
  2. Implement the creation input (using `AppTheme::shadow(Elevation::Control)`, where Tactile already includes `top_highlight()`, a 3–8 line multiline `Input`, 10 rotating placeholder phrases, fixed on the first when reduce motion is on): support choosing by button, pasting and dropping attachments (drop fades in a "Release to add attachments" overlay with `Presence`), importing asynchronously through `AppHandle::import_attachment` with validation of type, non-emptiness, single file ≤ 100 MB, text ≤ 400 KB and at most 20 attachments, with text attachments supporting "Restore to input"; project dropdown (current project + recent projects + "New project" by default); text model and reasoning tier popover (from `text_provider_settings`, showing a hint and a "Go to text model settings" `Button` when no text model is available); "Start creating" (`primary`, the decision area's default Enter submission): send the first message after opening an existing project, or go to A4 with the prompt prefilled for a new project.
  3. Implement the "Try" prompt block and the 4 quick-start cards ("Blank canvas" opens A4 directly; "Novel to storyboard", "Character sheet" and "Image to video" fill in the corresponding templates and focus the input).
  4. Implement the "Continue creating" cards for the 3 most recent projects (`Project/Card`: covers cached and lazily loaded by directory through `project_overview`, showing a placeholder block with the first character of the project name when missing; subtitle "n canvases · last opened time"; only the current project is annotated with running/needs-check status tags; "All projects" switches to `Route::Projects`).
  5. Implement the right column "Task queue" (unfinished tasks from `AppSnapshot::tasks()`, showing `localize_stage` stage copy, monospaced-number progress bars, cancel buttons and a count next to the title "n running"), "Agent activity" (the 20 most recent terminal/pending approval/failed/results-needing-check items, with "All / Needs attention" filters, clicking a pending approval jumps to the corresponding session's approval card, failures carry "Retry") and a closable "Tip" card (stored in `ui.home.tips_dismissed`).
  6. Implement `TrumanMapHomeView`: previs description, aspect ratio (16:9 / 9:16 / 2.39:1 / 1.85:1 / 4:3), duration (auto / 5 / 10 / 15 seconds), pasted reference image validation (≤ 4 PNG/JPEG/WebP/GIF images, ≤ 10 MB each and ≤ 20 MB total), 3 sample descriptions and a "My blockout scenes" list; clearly show a not-enabled notice before `trumanmap` is integrated.
- **Cautions and pitfalls**
  - The placeholder rotation timer runs only when `Route::Home` is visible, the window is focused and reduce motion is off, and stops immediately when the route changes or focus is lost (zero idle repaint).
  - Fake project status tags such as "Completed" or "Draft" are forbidden.
- **Logging**　Log quick-start clicks, creation starts and task cancellations with `logging::debug!(action = "home.start_creation", mode = "existing" | "new")`; do not log prompt text or attachment paths.
- **i18n**　Fill in `crates/ui/locales/home.yml` (including the 10 rotating placeholder phrases and blockout previs copy; key keys follow):

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `home.greeting.morning` | Good morning | 早上好 | — |
| `home.greeting.afternoon` | Good afternoon | 下午好 | — |
| `home.greeting.evening` | Good evening | 晚上好 | — |
| `home.subtitle` | What would you like to create today? | 今天要做点什么？ | 今天要做点什么？ |
| `home.composer.start` | Start creating | 开始创作 | 发送 |
| `home.composer.drop_hint` | Release to add attachments | 松开添加附件 | 松开添加附件 |
| `home.composer.restore_text` | Restore to input | 还原到输入框 | 还原到输入框 |
| `home.composer.no_model` | Configure a text model to start creating. | 配置文字模型后即可开始创作。 | 配置第三方模型后即可开始创作。 |
| `home.composer.err_too_large` | Attachments cannot be empty or exceed 100 MB. | 附件不能为空且不能超过 100 MB。 | 附件不能为空且不能超过 100 MB |
| `home.composer.err_text_limit` | Text attachments cannot exceed 400 KB. | 文本附件不能超过 400 KB。 | 文本附件不能超过 400 KB（400000 字节），请缩减内容后重试。 |
| `home.composer.err_max_count` | Up to 20 attachments per message. | 每条消息最多添加 20 个附件。 | 每条消息最多添加 20 个附件 |
| `home.quickstart.blank` | Blank canvas | 空白画布 | — |
| `home.quickstart.storyboard` | Novel to storyboard | 小说 → 分镜 | — |
| `home.quickstart.character` | Character sheet | 角色设定集 | — |
| `home.quickstart.img2vid` | Image to video | 图生视频 | — |
| `home.recent.title` | Continue creating | 继续创作 | 项目 |
| `home.recent.all` | All projects | 全部项目 | 更多 |
| `home.tasks.title` | Task queue | 任务队列 | — |
| `home.tasks.running` | %{count} running | %{count} 运行中 | — |
| `home.activity.title` | Agent activity | Agent 动态 | — |
| `home.activity.all` | All | 全部 | 全部 |
| `home.activity.needs_attention` | Needs attention | 需处理 | — |
| `home.tips.title` | Tip | 提示 | — |
| `home.truman.title` | Previs | 白模预演 | 白模预演 |
| `home.truman.generate` | Generate previs | 生成预演 | 生成预演 |

- **Tests**　`crates/ui/tests/home_view.rs`: use `TestWindowExt` to test that clicking a quick-start card fills the input and focuses it, that submitting an oversized/over-count attachment shows an error without issuing a request, that a text attachment can be restored to the input, the two paths of choosing an existing project and creating a new project, that clicking cancel in the task queue calls `AppHandle::cancel`, that closing a tip card writes `ui.home.tips_dismissed`, that sending is disabled and settings can be opened when there is no text model, and that with `ui.startupAnimation == false` and `reduced_motion == true` the page is presented statically immediately with zero timer repaints.
- **Completion conditions**　`cargo test -p ui --test home_view --locked` is fully green; check the light and dark visuals against A1 dark `34:14089` / light `39:20028`.

---

### UI-7 Projects page, new project and welcome/empty states (A2–A6, A8)

- **Purpose**　Implement the project list/grid page (search, sort, paging, open/rename/export archive/relocate/remove), the new project and non-empty directory conflict dialog (A4/A8), plus the first-run welcome (A5) and the project empty state (A6).
- **Prerequisites**　`UI-5`; real overview/rename/export of unopened projects depend on [app U6](app.md#u6-project-overview-rename-export-and-canvas-arrangement). Read `master:apps/web/src/pages/home/pages/projects/*` and `master:apps/web/src/pages/hello/index.vue`. Compare against prototype frames: A2 `39:14983`/`39:20882`, A3 `39:15230`/`39:21028`, A4 `39:15515`/`39:21204`, A5 `39:15658`/`39:21372`, A6 `39:15837`/`39:21437`, A8 `40:28599`/`41:29140`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/home/projects.rs` | Modify | `ProjectsView` (A2 grid, A3 list, A5 welcome, A6 empty state, paging and row menus) |
| `crates/ui/src/home/new_project.rs` | Modify | `open_new_project_dialog` (A4 form + A8 non-empty warning with prompt and switching) |
| `crates/ui/locales/projects.yml` | Modify | A2–A6, A8 and project action menus, directory check error entries |
| `crates/ui/tests/projects.rs` | Create | Grid/list toggle persistence, search/sort/paging, relocate missing directories, rename, export unopened projects, rejecting removal of the current project, A4/A8 four directory states, A5 language switching |

- **Interface**

```rust
pub struct ProjectsView { }
impl ProjectsView {
    pub fn new(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
}

pub fn open_new_project_dialog(
    initial_prompt: Option<String>,
    app_state: gpui_kit::Entity<crate::state::AppState>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
);
```

- **Steps**
  1. `ProjectsView`: when there are no projects and `helloCompleted` is unset, show the A5 welcome (title, explanation, language selector `ui.language` in the top right, a "Configure text model" entry when there is no text model, "New project…" and "Open project…"); when there are no projects, show the A6 empty state; when there are projects, show the toolbar ("Open project…", "New project…", search, status filter "All / Current project", sort "Last opened / Name", grid/list toggle stored in `ui.projects.view`) and a 12-items-per-page `Pagination`.
  2. Use `Project/Card` for the grid and `Project/TableRow` for the list (name, canvas count summary, currently open status, last opened time, aligned spine and tabular numbers). Row menu (`DropdownMenu` + `ContextMenu` from the same source):
     - Open: if the directory is missing, show the "Working directory not found" dialog ("Choose again…", "Cancel"), and after selecting call `relocate_project` to reopen;
     - Rename…: a dialog to enter a new display name (rejecting blanks), calling `rename_project`;
     - Export archive…: generate a sanitized file name through `project_export_file_name` → `select_save_file` → call `export_project` for the current project and `export_registered_project` for unopened projects;
     - Show in Finder: call `FileManager::reveal`;
     - Relocate…: choose a directory and call `relocate_project` (this is the project card's primary action when the directory is missing);
     - Remove from recent: no confirmation, no file deletion, calling `forget_project`; disabled with `error.app.project_is_open` for the currently open project.
  3. `open_new_project_dialog` (A4/A8): project folder (readonly `Input` + "Choose folder…"), hint copy and a multiline initial prompt. After choosing a directory, asynchronously call `check_project_directory` (with a request sequence number to prevent stale results from overwriting):
     - Does not exist or is not writable: inline error under the field, primary button disabled;
     - Empty folder: primary button "Create project" (`primary`);
     - Non-empty without a prompt: primary button becomes "Open project";
     - Non-empty with a prompt: show the A8 `Alert` warning "This folder already contains content…", and the primary button becomes "Remove prompt and open" (clearing the prompt and calling `create_project` to open it as an existing project).
     - On submission failure, keep the dialog open and show `localize_error` inline.
- **Cautions and pitfalls**
  - Cache `project_overview` by directory and `last_opened_ms`, and scan only the 12 items visible on the current page, never scanning hundreds of historical projects concurrently on the first frame.
  - A4/A8 dialogs open with `window.open_dialog` with a focus trap, and closing with Escape returns focus to the trigger button.
- **Logging**　Log `logging::debug!(action = "projects.rename" | "projects.export" | "projects.relocate" | "projects.forget" | "projects.create")`, without directory paths or project names.
- **i18n**　Fill in `crates/ui/locales/projects.yml`:

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `projects.action.open` | Open project… | 打开项目… | 打开项目 |
| `projects.action.new` | New project… | 新建项目… | 新建项目 |
| `projects.action.rename` | Rename… | 重命名… | 重命名 |
| `projects.action.export` | Export archive… | 导出项目包… | 打包导出 ZIP |
| `projects.action.reveal` | Show in Finder | 在访达中显示 | 以资源管理器打开 |
| `projects.action.relocate` | Relocate… | 重新定位… | 重新选择 |
| `projects.action.remove` | Remove from recent | 从最近列表移除 | 移除项目 |
| `projects.search.placeholder` | Search projects | 搜索项目 | — |
| `projects.filter.all` | All | 全部 | 全部 |
| `projects.filter.current` | Open project | 当前项目 | — |
| `projects.sort.recent` | Last opened | 最近打开 | — |
| `projects.sort.name` | Name | 名称 | 名称 |
| `projects.missing_dir.title` | Folder not found | 工作目录不存在 | 工作目录不存在 |
| `projects.missing_dir.body` | The folder for "%{name}" no longer exists. Choose its new location? | 项目“%{name}”的文件夹不存在，是否重新选择文件夹？ | 项目“{0}”的文件夹不存在，是否重新选择文件夹？ |
| `projects.new.title` | New project | 新建项目 | 新建项目 |
| `projects.new.folder_hint` | Project files and assets will be saved in this folder. | 项目文件和素材将保存在这个文件夹。 | 请先选择一个空文件夹作为工作目录，画布和素材会保存在这里。 |
| `projects.new.non_empty_warn` | This folder already contains files. Remove the initial prompt to open it as an existing project. | 此文件夹已有内容。移除初始指令后可按已有项目打开。 | 该文件夹不为空，请重新选择空文件夹；已有项目请使用“新建项目”入口或点击项目列表打开。 |
| `projects.new.remove_prompt_open` | Remove prompt and open | 移除指令并打开 | — |
| `projects.new.create` | Create project | 创建项目 | 创建项目 |
| `projects.welcome.title` | Welcome to Openflow | 欢迎使用 Openflow | — |
| `projects.empty.title` | No projects yet | 暂无项目 | — |

- **Tests**　`crates/ui/tests/projects.rs`: cover the grid/list toggle and `ui.projects.view` persistence, search/sort/12-item paging, opening a missing directory triggering relocation, rename calling `rename_project` (blank validation), exporting a non-current project calling `export_registered_project`, removal of the current project being disabled, button copy and submission behavior for the four A4/A8 directory states, and A5 language switching refreshing immediately.
- **Completion conditions**　`cargo test -p ui --test projects --locked` is fully green; check visuals against all 12 light and dark prototype frames A2/A3/A4/A5/A6/A8.

---

### UI-8 Global command palette (A7)

- **Purpose**　Implement the global command palette callable from any route with ⌘K (the workspace also supports ⌘P file mode and ⌘F canvas node mode), aggregating projects, current project files and canvas nodes, global assets, skills and desktop commands, meeting interaction budgets of opening ≤ 50 ms and key filtering ≤ 16 ms.
- **Prerequisites**　`UI-5`; read `master:apps/web/src/pages/workspace/panels/document/components/quickOpen.vue` and `master:apps/web/src/pages/workspace/panels/canvas/components/nodeSearch.vue`. Compare against prototype frames: A7 dark `39:16025` / light `39:21527`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/shell/command_palette.rs` | Modify | `CommandPaletteModal`, `CommandIndex` (background index building and prefix ordering) |
| `crates/ui/locales/command.yml` | Modify | Group titles, prefix hints, truncation hints, command names and empty state entries |
| `crates/ui/tests/command_palette.rs` | Create | ⌘K / ⌘P / `#` opening modes, multi-word and prefix ordering, 10,000-item scan cap and top 100 truncation, filter timing assertions, Escape closing and focus return, correct `CommandState` scroll positioning after zoom changes |

- **Interface**

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteInitialMode {
    All,
    Files,
    CanvasNodes,
    Commands,
}

pub fn open_command_palette(
    mode: PaletteInitialMode,
    app_state: gpui_kit::Entity<crate::state::AppState>,
    prefs: gpui_kit::Entity<crate::state::UiPreferences>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
);
```

- **Steps**
  1. Build the modal overlay with GPUI Kit `Command` / `CommandState` (the outer layer enters and exits through `motion.rs` `Presence` in 150 ms, layered with `colors.surface.scrim` and `AppTheme::shadow(Elevation::Popover)`), with clearly separated group titles: recent, projects, current project files, current canvas nodes, assets, skills, commands (never mixed).
  2. Build the index on a background thread (scanning current project files and canvas nodes with a 10,000-item cap, showing a truncation hint when exceeded), discarding stale indexes by project and revision version; on each keypress the foreground performs only multi-word literal matching over the in-memory index (all words must match, label prefix matches rank first, at most 100 items per group or overall), ensuring ≤ 16 ms.
  3. Support prefix filtering: `>` searches only commands, `@` only files, `#` only the current canvas nodes; selecting a canvas node switches to the corresponding canvas and calls `GraphController::fit_with_max_zoom(Some(&[node_id]), 0.4, 1.4, window)`; selecting a command dispatches exactly the same GPUI `Action` as the toolbar or menu.
  4. The footer shows the keyboard hints "↑↓ Select ↵ Open Esc Close"; the GPUI Kit `CommandState` automatically re-measures variable row heights when `window.rem_size()` changes, without the host calling re-measurement manually.
- **Cautions and pitfalls**
  - Each keypress must not trigger a disk or `AppHandle` asynchronous scan; the index is refreshed asynchronously when the panel opens or in the background changes, and foreground filtering is purely in-memory O(N).
  - Escape must close the panel and restore the focused control from before opening (such as an editor or the canvas).
- **Logging**　Log `logging::debug!(mode = ?mode, index_items, filter_ms, "command palette filtered")`, without the query string typed by the user.
- **i18n**　Fill in `crates/ui/locales/command.yml`:

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `command.placeholder` | Search projects, files, assets, or type > for commands… | 搜索项目、文件、素材，或输入 > 执行命令… | 输入文件路径或节点名称 |
| `command.group.recent` | Recent | 最近使用 | — |
| `command.group.projects` | Projects | 项目 | 项目 |
| `command.group.files` | Files | 当前项目文件 | 工作区文件 |
| `command.group.nodes` | Canvas nodes | 画布节点 | 画布节点搜索 |
| `command.group.assets` | Assets | 素材 | 素材库 |
| `command.group.skills` | Skills | 技能 | 技能 |
| `command.group.commands` | Commands | 命令 | 命令 |
| `command.truncated_100` | Showing top 100 matches. Refine your query. | 仅展示前 100 个匹配，请缩小范围。 | ，仅展示前 100 个匹配，请缩小范围 |
| `command.truncated_10000` | Workspace exceeds 10,000 entries; searching loaded entries only. | 工作区超过 10,000 个条目，仅搜索已读取部分。 | 工作区超过 10000 个条目，仅搜索已读取部分；其余文件可从文件树打开。 |
| `command.footer.hints` | ↑↓ Select · ↵ Open · Esc Close | ↑↓ 选择 · ↵ 打开 · Esc 关闭 | — |
| `command.empty` | No matching results | 没有匹配的结果 | 没有匹配的文件或节点 |

- **Tests**　`crates/ui/tests/command_palette.rs`: construct a simulated 10,000-item index and assert filtering takes < 16 ms with ≤ 100 results, prefix matches rank before infix matches, test the `>` / `@` / `#` prefix isolation, ↑↓/Enter executing commands, and Escape returning focus.
- **Completion conditions**　`cargo test -p ui --test command_palette --locked` is fully green; check visuals against A7 dark `39:16025` / light `39:21527`.

---

### UI-9 Workspace shell, tab model and splits

- **Purpose**　Implement the three-column workspace layout (`TitleBar`, `TabBar`, resizable left and right columns, center canvas/document/split switching, `StatusBar`), preview tabs and close stack, leave save guard and project archive export, providing a unified host for the canvas, documents and the AI assistant.
- **Prerequisites**　`UI-5`, `UI-P`; export archive file name sanitization depends on [app U6](app.md#u6-project-overview-rename-export-and-canvas-arrangement). Read `master:apps/web/src/pages/workspace/index.vue`, `workspaceMenu.vue`, `panels/document/index.vue` and `editorTab.vue`. Compare against prototype frames: B1 `34:14284`/`39:20219`, C2 `39:16476`/`39:22193`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/workspace/tabs.rs` | Modify | `TabStripModel` (preview tab replacement and pinning, duplicate parent paths, context menu `TabAction`, 20-entry close stack, drag reordering) |
| `crates/ui/src/workspace/workspace.rs` | Modify | `WorkspaceShell` (`TitleBar`, `TabBar`, `h_resizable` three columns and splits, `StatusBar` + `LiveRegion`, leave guard, project archive export and layout persistence) |
| `crates/ui/locales/workspace.yml` | Modify | Title bar, tab context menu, mode switching, leave-unsaved confirmation, status bar and export prompt entries |
| `crates/ui/tests/workspace_shell.rs` | Create | Preview tab replacement/double-click pinning/duplicate parent paths/⌘⇧T reopen, split switching and double-clicking the divider to 1:1, column width and collapse persistence restoration, leaving document/project save guards, export and cancel |

- **Interface**

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CenterMode {
    Canvas,
    Document,
    Split,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum WorkspaceTabTarget {
    Canvas(app::WorkspacePath),
    Document(app::WorkspacePath),
}

pub struct TabStripModel { }
impl TabStripModel {
    pub fn open_preview(&mut self, target: WorkspaceTabTarget);
    pub fn open_pinned(&mut self, target: WorkspaceTabTarget);
    pub fn pin_active(&mut self);
    pub fn close(&mut self, target: &WorkspaceTabTarget);
    pub fn close_others(&mut self, keep: &WorkspaceTabTarget);
    pub fn close_right(&mut self, pivot: &WorkspaceTabTarget);
    pub fn close_all(&mut self);
    pub fn reopen_closed(&mut self) -> Option<WorkspaceTabTarget>;
}

pub struct WorkspaceShell { }
```

- **Steps**
  1. `TabStripModel`: a single click in the file tree opens a preview tab (replacing the current unmodified preview tab); a double click, an edit dirty mark, or "Keep open" in the context menu pins it; duplicate tab names automatically show the parent directory name (the root directory is "Workspace"); closed items go onto a stack (max 20), supporting ⌘⇧T reopen, middle-click or ⌘W close, drag reordering and a full context menu.
  2. Title bar (`TitleBar`): keep the window drag region; breadcrumbs "project / directory / file" (clicking a directory segment locates it in the file tree); save state `Tag` (saved / unsaved / saving / save failed / conflict; clicking failed or conflict opens resolution); "History" (opens the AI assistant history conversations), "Share" (`project_export_file_name` → `select_save_file` → `export_project`, with a completion notification carrying "Show in Finder"), "Run" (disabled when the center area is not a canvas, switching to "Stop" while running).
  3. Tab row (`TabBar`): a fixed "Projects" `Button` (switches back to `Route::Projects` but keeps the project open), file tabs, a "+" menu (new canvas through `create_canvas`, new document, open file), and a segmented control on the right "Canvas / Document / Split"; the split's left side is the most recent document tab and the right side the most recent canvas tab; double-clicking the divider restores 1:1.
  4. Use `h_resizable` for the three columns (left 180–420 px, default 240, ⌘B collapse; center `flex_1().min_w_0()`; right 320–640 px, default 380, ⌘J collapse), disabling `DockArea`; open tabs, mode, column widths, split ratio and file tree expansion state are written to `ui.workspace_layouts` in `UiPreferences` per project directory (clamped to the current window size on restore).
  5. Before leaving document mode, flush and save; on failure stay and show a hint. Before leaving the project, flush and save documents and canvases; block leaving while a canvas save is in flight; on save failure show the `AlertDialog` "Unsaved project changes" ("Leave anyway" calls `close_project_discarding_unsaved` / "Stay in project").
  6. Status bar (`StatusBar`): on the left the save state and task summary (clicking opens the task queue overlay), on the right the canvas "n nodes · m edges" and zoom percentage or the document "rich text/source · encoding · saved", plus a mounted `LiveRegion` announcing state changes.
- **Cautions and pitfalls**
  - When switching away from a canvas tab, keep the open canvas's `CanvasPanel` background subscriptions alive so that in-flight generation task state is not lost.
  - Tab switching must take ≤ 100 ms and fully preserve view scroll position, selection and input drafts.
- **Logging**　Log `logging::debug!(mode = ?mode, tab_count, "workspace mode changed")` and export start/cancel/completion `logging::info!(task_id = %id, "project export finished")`.
- **i18n**　Fill in `crates/ui/locales/workspace.yml`:

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `workspace.titlebar.history` | History | 历史 | 历史对话 |
| `workspace.titlebar.share` | Export… | 分享 | 打包导出 ZIP |
| `workspace.titlebar.run` | Run | 运行 | — |
| `workspace.titlebar.stop` | Stop | 停止 | 停止生成 |
| `workspace.mode.canvas` | Canvas | 画布 | 画布 |
| `workspace.mode.document` | Document | 文档 | 文档 |
| `workspace.mode.split` | Split | 分栏 | — |
| `workspace.tab.projects` | Projects | 项目 | 项目 |
| `workspace.tab.root_dir` | Workspace | 工作区 | 工作区 |
| `workspace.tab.keep_open` | Keep open | 保留打开 | 保留打开 |
| `workspace.tab.close` | Close | 关闭 | 关闭 |
| `workspace.tab.close_others` | Close others | 关闭其他标签 | 关闭其他标签 |
| `workspace.tab.close_right` | Close to the right | 关闭右侧标签 | 关闭右侧标签 |
| `workspace.tab.close_all` | Close all | 关闭全部标签 | 关闭全部标签 |
| `workspace.tab.reopen` | Reopen closed tab | 重新打开已关闭标签 | 重新打开已关闭标签 |
| `workspace.tab.new_canvas` | New canvas… | 新建画布… | — |
| `workspace.tab.new_doc` | New document… | 新建文档… | 新建文件 |
| `workspace.leave.saving` | Canvas save is still in progress. Try leaving again shortly. | 画布操作尚未完成，请稍后退出。 | 画布操作尚未完成，请稍后退出 |
| `workspace.leave.unsaved_title` | Unsaved project changes | 项目未保存 | 项目未保存 |
| `workspace.leave.discard` | Leave anyway | 仍然退出 | 仍然退出 |
| `workspace.leave.stay` | Stay in project | 留在项目 | 留在项目 |
| `workspace.exit.confirm_title` | Leave current project? | 退出当前项目并返回首页？ | 是否退出当前项目并返回首页？ |
| `workspace.status.saved` | Saved | 已保存 | — |
| `workspace.status.unsaved` | Unsaved | 有未保存修改 | 尚未保存 |
| `workspace.status.saving` | Saving… | 保存中… | — |
| `workspace.status.nodes_edges` | %{nodes} nodes · %{edges} edges | 节点 %{nodes} · 连线 %{edges} | — |

- **Tests**　`crates/ui/tests/workspace_shell.rs`: test preview tab replacement and double-click pinning, duplicate-name tabs showing parent paths, reopening from the 20-entry close stack with ⌘⇧T, split switching and column width/collapse restoration across restarts, leaving a project with a failed save triggering the "Unsaved project changes" confirmation, and exporting the project archive and cancelling.
- **Completion conditions**　`cargo test -p ui --test workspace_shell --locked` is fully green; check the workspace shell's light and dark visuals against B1 `34:14284`/`39:20219` and C2 `39:16476`/`39:22193`.

---

### UI-10 Left file tree, outline and project file operations

- **Purpose**　Implement the four tabs in the workspace's left column (file tree with a collapsible outline, full-height outline, left-column assets and skills lists), supporting virtualized browsing of large projects, canvases expanded into nodes, 200 ms recursive filtering, multi-select batch operation progress and full keyboard/drag-and-drop/context menu support.
- **Prerequisites**　`UI-5`, `UI-P`; read `master:apps/web/src/pages/workspace/panels/document/components/fileTree.vue`. Compare against prototype frames: B1 `34:14284`/`39:20219`, C1 `39:16243`/`39:22058`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/workspace/file_tree.rs` | Modify | `LeftSidebarPanel`, `FileTreeView` (virtual list, 200 ms filtering, canvas node expansion, multi-select batch, 650 ms drag-hover expansion), `OutlineView` (virtual list), `LeftAssetsTab`, `LeftSkillsTab` |
| `crates/ui/locales/file_tree.yml` | Modify | File tree toolbar, multi-select batch progress, context menus, copy naming, delete confirmation and outline/skill entries |
| `crates/ui/tests/file_tree.rs` | Create | Virtualized rendering, sort rules, canvas node expansion, `assets/<id>` naming, 200 ms filtering, multi-select batch delete confirmation with cancel not calling `app`, rejecting drag-and-drop into oneself, full keyboard navigation |

- **Interface**

```rust
pub struct LeftSidebarPanel { }
impl LeftSidebarPanel {
    pub fn new(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
    pub fn reveal_path(&mut self, path: &app::WorkspacePath, cx: &mut gpui_kit::Context<Self>);
}
```

- **Steps**
  1. The file tree data model lazily loads directories with `list_project_entries`, sorting folders first, then by extension and name in natural order; canvas files can be expanded into nodes and group hierarchy; the `assets/<node_id>` subdirectory automatically resolves the corresponding node name and displays "node name · first 8 ID characters"; the expanded path set is persisted per project in `ui.workspace_layouts`.
  2. Header buttons: new file (default name `Document.md`, created exclusively through `AppHandle::create_project_file` and then opened), new folder, refresh; toolbar: filter box (200 ms debounce, matching file names, relative paths and canvas node names), quick open, full-text search (⌘⇧F), locate the active tab, multi-select toggle (when enabled, show a batch bar "n selected": copy, cut, delete, with batch operations showing "completed n / m" progress).
  3. Render the list with `v_virtual_list`, each row's stable `ElementId` being the canonical relative path (or `canvas_path + node_id`). A single click selects and previews (directories toggle expansion), and a double click or Enter opens pinned. When dragging to move onto a directory, hovering over a collapsed directory for 650 ms expands it automatically; dropping into itself or its subtree is rejected with a hint.
  4. Full keyboard support: ↑/↓/←/→, Home/End, Space, ⇧F10 (open context menu), ⌘C/⌘X/⌘V (copies named "name copy", "name copy 2"), F2 rename, Delete delete. The context menu covers: focus on canvas, open with…, new file…, new folder…, show in Finder, copy, cut, paste, copy relative path, copy absolute path, rename, delete (always confirmed through an `AlertDialog` naming the file or "the folder and all its contents", with click-outside close forbidden and cancel not calling `app`; attempting to delete the last canvas clearly shows `error.app.last_canvas`).
  5. The outline tab and the collapsible outline at the bottom of the file tree share the virtualized outline view: canvases show "node · canvas name" with group hierarchy and status dots, and clicking calls canvas focus; documents show the heading hierarchy extracted in the background, and clicking scrolls to it.
  6. The skills tab reads `list_skills`, and clicking inserts `/skill:<name>` into the AI assistant composer; the assets tab reuses the asset list component from `UI-16`.
- **Cautions and pitfalls**
  - Before deleting or renaming a canvas or an opened document, the validation boundary of `app` must be respected and the confirmation dialog must not be bypassed.
  - The 200 ms debounce timer of the filter input is cancelled immediately when the input is cleared or the view is unmounted, leaving no zombie tasks.
- **Logging**　Log batch file operations with `logging::debug!(action = "file_tree.batch_delete", total, completed, failed)`, without file paths.
- **i18n**　Fill in `crates/ui/locales/file_tree.yml`:

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `file_tree.tab.files` | Files | 文件 | 工作区文件 |
| `file_tree.tab.outline` | Outline | 大纲 | — |
| `file_tree.tab.assets` | Assets | 素材 | 素材库 |
| `file_tree.tab.skills` | Skills | 技能 | 技能 |
| `file_tree.action.new_file` | New file… | 新建文件… | 新建文件… |
| `file_tree.action.new_folder` | New folder… | 新建文件夹… | 新建文件夹… |
| `file_tree.action.refresh` | Refresh | 刷新文件树 | 刷新文件树 |
| `file_tree.action.locate` | Locate active tab | 定位当前标签 | 定位当前标签 |
| `file_tree.action.focus_node` | Focus on canvas | 在画布上聚焦 | 在画布上聚焦 |
| `file_tree.action.open_with` | Open with… | 打开方式… | 打开方式… |
| `file_tree.action.copy_rel_path` | Copy relative path | 复制路径（相对） | 复制路径（相对） |
| `file_tree.action.copy_abs_path` | Copy absolute path | 复制绝对路径 | 复制绝对路径 |
| `file_tree.filter.placeholder` | Filter files and nodes | 筛选文件与节点 | 搜索文件与节点 |
| `file_tree.batch.selected` | %{count} selected | 已选 %{count} 项 | 已选 {0} 项 |
| `file_tree.batch.progress` | Completed %{done} / %{total} | 已完成 %{done} / %{total} 项 | 已完成 {0} / {1} 项 |
| `file_tree.default_file_name` | Document.md | 文档.md | 文档.md |
| `file_tree.copy_suffix` | %{name} copy | %{name} 副本 | — |
| `file_tree.err.paste_into_self` | Cannot move a folder into itself or its subfolder. | 不能将文件夹粘贴到自身或其子目录。 | 不能将文件夹粘贴到自身或其子目录 |
| `file_tree.delete.title` | Delete "%{name}"? | 删除“%{name}”？ | 删除{0}？{1}此操作不可恢复。 |
| `file_tree.delete.confirm` | Delete | 删除 | 删除 |

- **Tests**　`crates/ui/tests/file_tree.rs`: test folder-first sorting, canvas expansion to nodes and groups, `assets/<node_id>` label mapping, 200 ms filtering, multi-select batch delete showing an explicit confirmation with cancel not calling `delete_project_entry`, rejecting drops into one's own subtree, deleting the last canvas showing `app.last_canvas`, and the arrow-key/F2/Delete keyboard flow.
- **Completion conditions**　`cargo test -p ui --test file_tree --locked` is fully green; check the left column's light and dark visuals against B1 `34:14284`/`39:20219`.

---

### UI-11a Canvas incremental projection, `NodeViewModel` cache and reference index

- **Purpose**　Implement the pure data projection layer `CanvasProjection` targeting **1000 nodes + 3000 cross-referencing edges**, the `NodeViewModel` cache, `ReferenceIndex` (O(degree) adjacency and reference order indexing) and three-tier zoom detail classification, and lock the zero-redundant-rebuild invariants with deterministic workload counters in CI.
- **Prerequisites**　`UI-5`, `UI-P`; read `crates/canvas/src/{document.rs,session.rs}` and `library/node-graph/src/{contracts.rs,data.rs}` to confirm the exact signatures of `Arc<Node>` / `Arc<Edge>` and `GraphData::replace`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/canvas/projection.rs` | Modify | `CanvasProjection`, `NodeViewModel`, `ReferenceIndex`, `ZoomTier`, `ProjectionOutcome` |
| `crates/ui/tests/canvas_projection.rs` | Create | Incremental projection of 1000 nodes + 3000 edges, zero `GraphData::replace` when changing one node's text, zero rebuilds when resubscribing unchanged nodes, zero projections on viewport changes, O(degree) reference highlighting and `data.referenceOrder` ordering tests |

- **Interface**

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomTier {
    Full,
    SimplifiedCard,
    ColorBlock,
}

#[derive(Clone, Debug)]
pub struct NodeViewModel {
    pub id: app::NodeId,
    pub node_type: gpui_kit::SharedString,
    pub title: gpui_kit::SharedString,
    pub summary: gpui_kit::SharedString,
    pub detail_meta: Option<gpui_kit::SharedString>,
    pub run_state: Option<app::NodeRunState>,
    pub quote_label: Option<gpui_kit::SharedString>,
    pub has_image: bool,
    pub image_key: Option<gpui_kit::SharedString>,
}

#[derive(Clone, Debug, Default)]
pub struct ReferenceIndex {
    incoming: std::collections::HashMap<app::NodeId, Vec<app::EdgeId>>,
    outgoing: std::collections::HashMap<app::NodeId, Vec<app::EdgeId>>,
    neighbors: std::collections::HashMap<app::NodeId, Vec<app::NodeId>>,
    ordered_refs: std::collections::HashMap<app::NodeId, Vec<app::NodeId>>,
}

impl ReferenceIndex {
    pub fn rebuild(doc: &app::CanvasDocument) -> Self;
    pub fn related_edges(&self, node: &app::NodeId) -> impl Iterator<Item = &app::EdgeId>;
    pub fn related_nodes(&self, node: &app::NodeId) -> &[app::NodeId];
    pub fn ordered_references(&self, node: &app::NodeId) -> &[app::NodeId];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProjectionOutcome {
    pub graph_replaced: bool,
    pub rebuilt_nodes: usize,
    pub reference_index_rebuilt: bool,
}

pub struct CanvasProjection { }
impl CanvasProjection {
    pub fn new(counters: std::sync::Arc<crate::perf::WorkloadCounters>) -> Self;
    pub fn sync_full(
        &mut self,
        doc: &app::CanvasDocument,
        graph: &gpui_kit::Entity<node_graph::GraphData>,
        cx: &mut gpui_kit::App,
    ) -> ProjectionOutcome;
    pub fn apply_change(
        &mut self,
        doc: &app::CanvasDocument,
        change: &app::CanvasChange,
        graph: &gpui_kit::Entity<node_graph::GraphData>,
        cx: &mut gpui_kit::App,
    ) -> ProjectionOutcome;
    pub fn apply_run_states(
        &mut self,
        updates: &[(app::NodeId, app::NodeRunState)],
    ) -> bool;
    pub fn apply_node_measured(&mut self, node: &app::NodeId, size: node_graph::Size);
    pub fn view_model(&self, node: &app::NodeId) -> Option<&NodeViewModel>;
    pub fn references(&self) -> &ReferenceIndex;
    pub fn node_count(&self) -> usize;
    pub fn edge_count(&self) -> usize;
    pub fn detail_level(zoom: f32) -> node_graph::DetailLevel;
    pub fn zoom_tier(zoom: f32) -> ZoomTier;
}
```

- **Steps**
  1. Cache each node as `HashMap<NodeId, (Arc<Node>, NodeViewModel, GraphNode)>`; in `sync_full`, compare the cached pointer first by `Arc::ptr_eq` for each new node and skip construction entirely when pointers are equal (0 allocations, 0 string truncations).
  2. In `apply_change`, iterate only the added, removed and modified nodes and edges marked by `change`; compare old and new `GraphNode` geometry/port/layer fields and edge sets: if only body text, title, run state or quote changed, **do not call** `GraphData::replace`, update only the corresponding `NodeViewModel` and return `graph_replaced: false`.
  3. Rebuild `ReferenceIndex` (O(V + E)) only when `change.edges_changed()` or an edge is added/removed or `data.referenceOrder` is modified; hover and selection highlighting of related nodes and edges are direct table lookups O(degree).
  4. `NodeViewModel::summary` truncates body text to the first 200 Unicode characters (plain text, no Markdown parsing, no file reads, no JSON formatting); the title prefers `data.label`, falls back to the legacy top-level `label`, then finally to the localized node type name.
  5. Implement three-tier zoom classification: `detail_level(zoom)` returns `DetailLevel::Full` when `zoom >= 0.5`, otherwise `DetailLevel::Simplified`; `zoom_tier(zoom)` returns `Full` when `>= 0.5`, `SimplifiedCard` for `0.25..0.5` and `ColorBlock` when `< 0.25`.
  6. Increment `WorkloadCounters` on every node rebuild, `GraphData::replace` call, `ReferenceIndex` rebuild and projection run, so CI can assert precisely.
- **Cautions and pitfalls**
  - `ViewportChanged` must never call any `CanvasProjection` method.
  - `NodeMeasured` writes only to the host's measurement table (used by `arrange_canvas`) and must never submit a `CanvasCommand` or pollute the undo stack.
  - Truncate text on `char` boundaries to avoid panicking when slicing multi-byte UTF-8.
- **Logging**　At the end of `sync_full` / `apply_change` log `logging::trace!(nodes = self.node_count(), rebuilt = outcome.rebuilt_nodes, graph_replaced = outcome.graph_replaced, "canvas projection updated")`.
- **i18n**　No new entries (a pure projection layer; fallback type names are mapped by the caller).
- **Tests**　`crates/ui/tests/canvas_projection.rs`: load the `UI-P` 1000-node + 3000-edge fixture and assert:
  - Changing 1 node's body: `rebuilt_nodes == 1`, `graph_replaced == false`, `reference_index_rebuilt == false`, projection time < 2 ms;
  - Resubscribing the same `CanvasDocument`: `rebuilt_nodes == 0`, `graph_replaced == false`;
  - Moving 1 node: `rebuilt_nodes == 1`, `graph_replaced == true`, `reference_index_rebuilt == false`;
  - Batch updating 50 `NodeRunState`s: `graph_replaced == false`, `projection_runs == 0`;
  - `ReferenceIndex::ordered_references` matches `data.referenceOrder` and 1000 adjacency queries take < 1 ms.
- **Completion conditions**　`cargo test -p ui --test canvas_projection --locked` is fully green and all workload count assertions pass.

---

### UI-13 Canvas save state, conflict dialog and external changes

- **Purpose**　Implement canvas save state display, the disk conflict dialog (reload / save copy / second confirmation overwrite), the external modification and removal banner and the manual reload entry when watching degrades, protecting canvas edit data from loss.
- **Prerequisites**　`UI-5`, `UI-P`; read `docs/migration/modules/app.md#保存与冲突` and `master:apps/web/src/pages/workspace/panels/canvas/index.vue`. Compare against prototype frames: C3 `39:16801`/`39:22445`, C8 `41:28714`/`41:29913`, C10 `41:31146`/`41:31743`, C11 `41:31999`/`41:32315` (the conflict and overwrite interaction patterns are reused).
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/canvas/save_status.rs` | Modify | `CanvasSaveBanner`, `open_canvas_conflict_dialog`, `open_canvas_overwrite_confirm`, `CanvasSaveBadgeState` |
| `crates/ui/tests/canvas_save_status.rs` | Create | External modification (automatic hint when clean / confirmed reload when dirty), file removal and recreation confirmation, three save conflict resolutions (reload/save as/second confirmation overwrite), `app.stale_edit` race handling, manual reload when watching degrades |

- **Interface**

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasSaveBadgeState {
    Saved,
    Unsaved,
    Saving,
    Conflict,
    Failed,
}

pub fn canvas_save_badge(state: &app::CanvasSaveState) -> CanvasSaveBadgeState;

pub fn open_canvas_conflict_dialog(
    canvas: app::CanvasId,
    file_name: String,
    external_removed: bool,
    app_state: gpui_kit::Entity<crate::state::AppState>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
);
```

- **Steps**
  1. Map `CanvasSaveState` (`is_modified()`, `save_error()`, `external_change()`) to the `CanvasSaveBadgeState` of the title bar and status bar; clicking the `Conflict` or `Failed` tag directly opens the corresponding resolution dialog or retries the save.
  2. On `AppEvent::ExternalChange` pointing at the current canvas: when the file was modified, show a non-blocking banner at the top of the canvas (`workspace.file.external_modified` + a "Reload from disk" `Button`); when the file was removed, show `workspace.file.external_removed` + "Save copy…" / "Recreate in place…"; clear the banner on resubscription or a `change: None`.
  3. Conflict dialog (following the C3 layout): "Cancel", "Reload" (second confirmation to discard unsaved changes when dirty → `save_canvas(id, Some(SaveResolution::Reload { edit_revision }))`, handling `CanvasReloaded { previous, canvas }` to replace the slot ID), "Save copy…" (enter a new path in the project → `SaveResolution::SaveCopy`), "Overwrite…" (enter a second confirmation `AlertDialog` following the C8 layout → `SaveResolution::Overwrite`).
  4. If `SaveResolution::Reload` returns `app.stale_edit` (new edits appeared during confirmation), keep the dialog and ask for confirmation again; when watching degrades (`app.workspace_watcher_unavailable`), keep a "Reload from disk" entry in the banner/title bar.
- **Cautions and pitfalls**
  - Overwriting the disk version must require two explicit actions (conflict dialog "Overwrite…" → second `AlertDialog` "Overwrite"); a single-click overwrite is strictly forbidden.
  - `CanvasReloaded` issues a new `CanvasId`, and all subscriptions and pending task references must switch to the new ID in sync.
- **Logging**　Log `logging::info!(action = "canvas.conflict_resolve", resolution = "reload" | "save_copy" | "overwrite")`, without file paths.
- **i18n**　Reuse the `workspace.file.*` keys in `errors.yml` and the conflict dialog shared keys of `UI-14` (or add canvas-specific conflict titles in `canvas.yml`; keep `UI-11b` and `UI-13` disjoint — this task reuses the `errors.yml` handoff keys + the `workspace.yml` save tags and does not change `canvas.yml`, ensuring zero file conflicts in wave 3a).
- **Tests**　`crates/ui/tests/canvas_save_status.rs`: simulate an external disk modification and trigger `app.conflict`, then verify in order that clicking "Cancel" does not call `save_canvas`, clicking "Reload" updates the `CanvasId`, clicking "Overwrite…" shows a second confirmation and cancelling does not overwrite, confirming calls `SaveResolution::Overwrite`, and manual reload is available under the `app.workspace_watcher_unavailable` degradation.
- **Completion conditions**　`cargo test -p ui --test canvas_save_status --locked` is fully green; check the dialog and notification layouts against the C3/C8/C10/C11 light and dark prototype frames.

---

### UI-12 Node card skeleton, thumbnail cache and basic built-in nodes (text / image / group)

- **Purpose**　Implement the three-tier detail node card skeleton shared by all canvas nodes (including `AppTheme::shadow(Elevation::Node)` and the running-state breathing motion), the 256 MiB viewport-priority LRU background thumbnail decode cache, and the rendering and editing interactions of the three built-in node types (text, image, group), ensuring smooth zooming without dropped frames in a 1000-node scene with 100 image nodes.
- **Prerequisites**　`UI-11a` (wave 3b, merging before `UI-11b` independently); read `master:packages/nodeScaffold/src/nodeSkeleton.vue`, `master:packages/nodes/{textNode,imageNode}/src/index.vue` and `library/rich-text/src/contracts.rs`. Compare against prototype frames: B1 `34:14284`/`39:20219`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/canvas/node_card.rs` | Modify | `NodeCardRenderer` (`ZoomTier::{Full, SimplifiedCard, ColorBlock}` three-tier rendering, `AppTheme::shadow(Elevation::Node)`, double-click/F2 title rename, port rows, selection/hover reference highlighting, running-state `Keyframes` breathing) and `ThumbnailCache` (256 MiB LRU + viewport-priority background decode queue + offscreen cancellation) |
| `crates/ui/src/canvas/nodes/basic.rs` | Modify | `TextNodeView` (200-character summary, activation opens `RichTextEditor`/source switch), `ImageNodeView` (thumbnail, activation opens C5, entries for compare original/inpaint/relight/change angle/panorama/split grid/annotate tools), `GroupNodeView` (title and translucent background color) and degraded cards for nodes of unavailable modules |
| `crates/ui/locales/canvas_nodes.yml` | Modify | Node card actions (refresh/remove/more/input/output), basic nodes and common tool menu entries |
| `crates/ui/tests/canvas_nodes_basic.rs` | Create | Three-tier zoom detail switching (< 0.25 zero text layout), `ThumbnailCache` 256 MiB eviction and offscreen cancellation, text node activation opening `RichTextEditor` and falling back to the source `Editor` on `UnsupportedStructure`, image node activation opening the viewer, unavailable module nodes showing a degradation hint without data changes, running breathing stopping when not running or under `reduced_motion` |

- **Interface**

```rust
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ThumbnailKey {
    pub path: gpui_kit::SharedString,
    pub revision_tag: gpui_kit::SharedString,
    pub bucket_px: u16,
}

pub struct ThumbnailCache { }
impl ThumbnailCache {
    pub fn new(max_bytes: usize) -> Self;
    pub fn request(
        &mut self,
        key: ThumbnailKey,
        source_path: std::path::PathBuf,
        in_viewport: bool,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Option<std::sync::Arc<gpui_kit::Image>>;
    pub fn mark_visible(&mut self, visible_keys: &std::collections::HashSet<ThumbnailKey>);
    pub fn bytes_used(&self) -> usize;
}
```

- **Steps**
  1. Implement `ThumbnailCache` (default cap 256 MiB): a background thread pool decodes and scales PNG bytes to the target `bucket_px` (device pixel ratio aligned to 128 / 256 / 512 / 1024) through `image` and builds `Arc<gpui_kit::Image>`; when scrolling out of the viewport plus overscan, `mark_visible` cancels queued offscreen decode tasks that have not started; evict by LRU when exceeding 256 MiB and record `debug` statistics.
  2. Implement `NodeCardRenderer`:
     - `ZoomTier::Full` (`zoom >= 0.5`): the card container applies `AppTheme::shadow(Elevation::Node)` (Precision returns an empty list and layers through `border/default`; Tactile automatically includes the outer shadow and the 1 px top inner highlight, without adding `top_highlight()` again); the top status dot runs a 1.2 s breathing pulse through `motion.rs` `Keyframes` when `NodeRunState::Running` (stopping immediately to a static state color when leaving the running state, leaving the viewport or when `reduced_motion == true`, with zero idle repaint); icon, title (double-click or F2 inline rename, IME safe), metadata, type label, action buttons (refresh / remove / more); the body area dispatches through `canvas::nodes::render_node_body` pre-declared by `UI-1`; bottom "Input / Output" port rows.
     - `ZoomTier::SimplifiedCard` (`0.25..0.5`): only the title bar and status color, without rendering body text, shadow details or port labels.
     - `ZoomTier::ColorBlock` (`< 0.25`): only renders the rounded color block and status dot with zero text layout.
     - `NodeViewModel` caches the text summary (≤ 200 characters), and `render` never parses Markdown or reads the disk.
  3. Implement `TextNodeView`: the default state shows a 200-character plain text summary (SRT/VTT subtitles as plain text); after activation, edit `assets/<id>/content.md` in a popover/editing state with `RichTextEditor::open`, falling back to the source `Editor` on `EditError::UnsupportedStructure`; when reading fails provide "Copy text" and "Reload from disk".
  4. Implement `ImageNodeView`: the empty state shows "Upload" and "Choose from assets" `Button`s; with an image, show the `ThumbnailCache` thumbnail and resolution, and activation opens the C5 image viewer; the selection toolbar at the top provides entries for compare original, panorama, inpaint (annotate then generate a child node), adjust lighting, change angle, split grid, replace image, annotate and more retouch/matting tools (depending on media processing or generation tasks).
  5. Implement `GroupNodeView` and degraded cards for nodes of modules not yet ready (`media`, `scene`, `plugins`) ("This node requires X", with data preserved verbatim).
- **Cautions and pitfalls**
  - `ThumbnailCache` may decode only from validated paths returned by `app` (`ProjectFileSource::absolute_path` / `AssetFileSource::absolute_path`) and must never join paths itself.
  - Update the node card layout measurement cache when node size or `window.rem_size()` changes.
- **Logging**　Log thumbnail decode failures with `logging::warn!(bucket_px, "thumbnail decode failed")` (without the path); log cache eviction at `trace`.
- **i18n**　Fill in `crates/ui/locales/canvas_nodes.yml` (node card skeleton and basic built-in node entries; wave 4a's `UI-17` appends generation node specific entries serially, with no concurrent conflict):

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `node.port.input` | Input | 输入 | — |
| `node.port.output` | Output | 输出 | — |
| `node.action.refresh` | Refresh node | 刷新节点 | 刷新节点 |
| `node.action.remove` | Remove node | 移除节点 | 移除节点 |
| `node.action.more` | More actions | 更多操作 | 更多操作 |
| `node.action.save_asset` | Save to assets… | 保存到素材库… | 保存到素材库 |
| `node.empty.upload` | Upload | 上传 | 上传 |
| `node.empty.pick_asset` | Choose from assets… | 从素材库选择… | 全局素材库 |
| `node.text.edit` | Edit text | 编辑文本 | 编辑文本 |
| `node.text.reload_disk` | Reload from disk | 重新读取磁盘 | 重新读取磁盘 |
| `node.text.copy_body` | Copy text | 复制正文 | 复制正文 |
| `node.image.compare` | Compare original | 对比原图 | — |
| `node.image.inpaint` | Inpaint | 涂抹重画 | — |
| `node.image.relight` | Adjust lighting | 调整光线 | — |
| `node.image.angle` | Change angle | 更换视角 | — |
| `node.image.split_grid` | Split grid | 分格切图 | — |
| `node.image.annotate` | Annotate | 标记 | — |
| `node.unavailable` | This node requires %{module}. | 此节点需要 %{module}。 | — |

- **Tests**　`crates/ui/tests/canvas_nodes_basic.rs`: test the rendering differences of the three `ZoomTier` tiers, `ThumbnailCache` LRU eviction and offscreen cancellation with a small custom cap (such as 1 MiB), text node activation opening `RichTextEditor` and falling back to source without losing characters for unsupported structures, title double-click rename committing `RenameNodes` and Escape cancelling, and that breathing animation triggers no timer repaints when not running or when `reduced_motion == true`.
- **Completion conditions**　`cargo test -p ui --test canvas_nodes_basic --locked` is fully green; check the node card light and dark visuals against B1 `34:14284`/`39:20219`.

---

### UI-11b Canvas panel interaction, edge presentation, add node (B2) and the 1000-node benchmark

- **Purpose**　Wire the controlled `node-graph` host (including the edge presentation extension), `CanvasProjection` and `UI-12` node cards into the real canvas panel `CanvasPanel`, implementing the three empty states, the floating toolbar and backdrop blur material, zoom, minimap, selection toolbar and selection connect handles, the add node menu (B2), context menus, full keyboard and clipboard/drag and drop, and verify the frame time budget for 1000 nodes + 3000 cross-referencing edges in `canvas_bench`.
- **Prerequisites**　`UI-9`, `UI-11a`, `UI-12`, `UI-P` and [node-graph task specification T10](node-graph.md#t10-host-interaction-and-edge-presentation-extensions); real integration of automatic layout and asset drag-in depends on [app U6](app.md#u6-project-overview-rename-export-and-canvas-arrangement) and [app U7](app.md#u7-global-asset-library-and-canvas-asset-conversion). Read `master:apps/web/src/pages/workspace/panels/canvas/{index.vue,canvasHost.vue,canvasDrop.ts}` and `components/{nodeMenu,canvasControls,selectionToolbar,nodeSearch}.vue`, plus `library/node-graph/src/{element.rs,controller.rs,minimap.rs}`. Compare against prototype frames: B1 `34:14284`/`39:20219`, B2 `37:14669`/`39:21744`, C7 `39:19456`/`39:23245`, C9 `41:30805`/`41:31402`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/canvas/panel.rs` | Modify | `CanvasPanel`, `AddNodePopover` (B2), `SelectionToolbar`, `SelectionConnectHandle`, `EdgePresentation` assembly, context menus and all shortcut/clipboard/drag-and-drop handling |
| `crates/ui/examples/canvas_bench.rs` | Modify | Wire the `UI-P` skeleton to the real `CanvasPanel`, `CanvasProjection` and `UI-12` node cards (1000 nodes + 3000 edges + 10% image nodes), outputting pan/zoom/drag/fit/select-all p50/p95/p99 and per-command projection time |
| `crates/ui/locales/canvas.yml` | Modify | Canvas empty states, toolbar, zoom, add node B2, selection toolbar, context menus, shortcut hints, clipboard and drag and drop C7/C9 entries |
| `crates/ui/tests/canvas_panel.rs` | Create | Drag release commits once, Alt/⌥⌘ drag copy undone in the same batch, rejected invalid connections, selection connect handle backtracking match, double-clicking the canvas opening B2, O(degree) edge highlighting when hovering nodes and the `EdgePresentation` flow toggle/automatic pause on pan, clipboard tokens/cross-project/bitmap/text, drag and drop C7/C9 and Escape cancel, arrange canvas undo, focus and full keyboard |

- **Interface**

```rust
pub struct CanvasPanel { }
impl CanvasPanel {
    pub fn new(
        canvas_id: app::CanvasId,
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        counters: std::sync::Arc<crate::perf::WorkloadCounters>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
    pub fn focus_node(&mut self, node_id: &app::NodeId, window: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<Self>);
    pub fn zoom_percent(&self) -> u32;
}
```

- **Steps**
  1. Wire `CanvasPanel` to `node_graph::NodeGraph::new(("canvas-graph", canvas_id.as_u64()), graph_data)`: pass `.selection`, `.viewport`, `.config` (zoom 0.2–8.0, grid snap 16 px, tools Select/Pan/Marquee), `.controller(&self.controller)`, `.detail_level(CanvasProjection::detail_level)`, `.edge_presentation(EdgePresentation::new().with_visible(...).with_active_color(...).with_highlighted_edges(...).with_animated(...).with_reduced_motion(...))` (aggregating `ReferenceIndex`'s O(degree) adjacent edges of hovered/selected nodes, overall edge visibility, computing the highlight color from `general.canvasEdgeColorMode` / `general.canvasEdgeColor`, and controlling the flow animation from `general.canvasEdgeAnimationEnabled && !viewport_moving && motion.allows_ambient()`), `.validate_connection` (pre-checking by `ReferenceIndex` and port type rules: rejecting self-connections, supporting `*`/arrays, forbidding image and audio coexisting for audio generation), `.node_renderer` (delegating to `UI-12` node cards) and `.on_event`.
  2. Implement the mapping of all `GraphEvent`s:
     - `NodesMoved` → one `MoveNodes` (one `FinishGroupDrag` when crossing groups into the smallest deepest group; `DuplicateNodes` + `FinishGroupDrag` in the same batch when dragging with `Alt` / `⌥⌘` to copy);
     - `NodeResized` → `ResizeNodes` (groups at least 120×80);
     - `NodeMeasured` → write to `CanvasProjection::apply_node_measured` (no command triggered);
     - `CanvasDoubleClicked { position }` → open the B2 `AddNodePopover` at the canvas drop point;
     - `NodeHovered(node_id)` → look up `ReferenceIndex` to update the `EdgePresentation` hover-related edge set (**zero projections, zero `GraphData::replace`**);
     - `Connected` → `Connect`; `ConnectionDropped` → open a B2 popover listing only compatible types at the drop point, and connect automatically after selection;
     - `ViewportChanged` → only update the transient `self.viewport` and set `viewport_moving = true` to pause the edge flow animation (**zero projections, zero `GraphData::replace`**), and after a 300 ms gesture pause submit a single `SetViewport` and return to idle;
     - `EdgeActivated` → select the edge and show a "Disconnect" button at its midpoint; `EdgeRemoveRequested` → `DeleteEdges`;
     - `Drop { position, payload: DropPayload::Files(files) }` → render a C7 drop ghost placeholder card with `Presence` "Release to create an image/video/audio/text node", and on release call `import_files_to_canvas` and show the C9 "Added to canvas" + "Undo" notification, triggering a single 450 ms `Keyframes` highlight border flash on the new nodes (`reduced_motion` degrades to the instant selected state), cancelling on drag-out or Escape.
  3. Implement the three empty states (no canvas, empty canvas with 4 quick generation buttons, no nodes in the viewport with a "Return to nodes" `GraphController::fit`), with floating control materials uniformly using `AppTheme::shadow(Elevation::Panel)` (Tactile already includes the inner highlight, so do not add `top_highlight()` again) and switching the surface based on `style.material.backdrop_blur > px(0.)` (Precision uses `colors.surface.panel`; Tactile uses a high-opacity `colors.surface.raised` + hairline layering as the material fallback while `gpui-pre 0.3.15` has no element-level blur API): top-left toolbar (`+ Node`, select/hand/marquee, node search, auto arrange `arrange_canvas` + a one-time "Undo arrange" hint, grid snap 16 px, show/hide edges, show/hide minimap, help menu including an external `Link`), bottom-left zoom control (wheel 1% fine adjustment and 20%–800% input, fit) and the bottom-right collapsible `MiniMap`.
  4. Implement the selection toolbar (selection count, single-selection run entry, group 11-color swatches + custom opacity default 25%, horizontal/vertical/grid arrangement at 80 px, create copy preserving incoming edges, group/merge groups/ungroup, save to asset library, delete) and the **selection connect handle** (a dashed round handle on the right of a multi-selection or group; dragging to a target node backtracks and matches the source port, draws valid/invalid preview lines, auto-pans near edges within 40 px, and on empty drop opens a B2 popover listing only nodes that accept all source types).
  5. Implement the B2 `AddNodePopover` (entering and exiting through `motion.rs` `Presence` in 150 ms, `Elevation::Popover`): a top search box + node display grouped into at most 3 levels per `general.nodeMenu` with aliases/hidden rules, supporting five entry points (canvas double-click, context menu, Tab, toolbar and dropping a port on empty space) and full ↑↓/→/←/Enter/Esc keyboard navigation.
  6. Hold a `FocusHandle` with `.tab_stop(true)`, and handle Delete/Backspace, ⌘A/C/X/V/D/Z/⇧⌘Z/G/⌥⌘G/⇧⌘G/F/0/=/−, Tab, V/H, Alt+Shift+F, Space for temporary hand tool, arrow-key nudging (commit once on release), F2 rename and Escape to cancel dragging or clear the selection per `general.canvasShortcuts`. For a single selected image output node, ⌘C copies the bitmap and shows "Image copied"; the rest go through `copy_canvas_nodes` / `paste_canvas_nodes`; files or plain text in the system clipboard create the corresponding node. `focus_node` calls `GraphController::fit_with_max_zoom(Some(&[node_id]), 0.4, 1.4, window)`.
  7. Track open interaction previews in the canvas host. Reuse the viewport, zoom, active tab and node geometry, and update the visibility of the current preview after these states change, cancelling when a node is deleted or the canvas is left. Check only nodes that have previews, use the real visible area and exclude the overscan area, and never start or stop background tasks directly from `node_renderer`.
  8. Update `crates/ui/examples/canvas_bench.rs` to drive the real `CanvasPanel` through the 1000-node + 3000-edge (10% image) pan, zoom, drag, fit, per-command submit and select-all benchmarks and check the budget.
- **Cautions and pitfalls**
  - `node-graph` does not hold a `FocusHandle`; never rely on `node-graph`'s default Delete behavior; all canvas shortcuts are handled uniformly by `CanvasPanel`, and editing shortcuts are yielded when text editing inside a node has focus.
  - Related edge highlighting and flow keep highlighted edges and ports visible through `EdgePresentation` even when edges are hidden; they stop automatically during viewport movement or when `reduced_motion == true` (zero timer repaint when idle with no selection/hover).
  - Deleting nodes requires confirmation per the rules (show a hint when a group contains undeletable nodes); cancel does not call `apply_canvas`.
- **Logging**　Log `logging::debug!(action = "canvas.arrange" | "canvas.paste" | "canvas.drop", count)`; drag and viewport frame events are at most `trace`.
- **i18n**　Fill in `crates/ui/locales/canvas.yml`:

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `canvas.empty.no_canvas` | Open or create a canvas to start creating. | 从左侧打开或新建画布开始创作。 | 从左上角打开一个画布，就可以开始创作啦 |
| `canvas.empty.no_nodes` | Double-click the canvas to add a node | 双击画布添加节点 | 双击画布 自由生成节点 |
| `canvas.empty.out_of_view` | No nodes in the current view | 当前视窗没有节点 | 当前视窗没有节点 |
| `canvas.empty.return_to_nodes` | Return to nodes | 返回节点 | 返回节点 |
| `canvas.toolbar.add_node` | Add node | 添加节点 | 添加节点 |
| `canvas.toolbar.select` | Select | 移动 | 移动 |
| `canvas.toolbar.pan` | Hand tool | 抓手工具 | 抓手工具 |
| `canvas.toolbar.marquee` | Marquee select | 框选与多选 | 框选与多选 |
| `canvas.toolbar.arrange` | Auto arrange | 自动排列 | 整理画布 |
| `canvas.toolbar.undo_arrange` | Undo arrange | 撤销整理 | 撤销整理 |
| `canvas.toolbar.snap` | Snap to grid | 网格吸附 | 开启网格吸附 |
| `canvas.toolbar.edges` | Toggle connections | 显示 / 隐藏连线 | 显示连线 |
| `canvas.toolbar.minimap` | Toggle minimap | 显示 / 隐藏地图 | 显示地图 |
| `canvas.zoom.fit` | Fit | 适配 | 适应视图 |
| `canvas.add_node.placeholder` | Search nodes… | 搜索节点… | 搜索节点名称或类型 |
| `canvas.add_node.no_compatible` | No compatible nodes | 没有可连接的节点 | 没有可连接的节点 |
| `canvas.add_node.created_unconnected` | Node created, but no compatible port could connect. | 节点已创建，但没有兼容的端口可连接。 | 节点已创建，但没有兼容的端口可连接。 |
| `canvas.selection.count` | %{count} selected | 选中 %{count} 个节点 | 已选 {0} 项 |
| `canvas.selection.run_node` | This node only | 仅此节点 | — |
| `canvas.selection.run_downstream` | Run from here | 从此运行 | — |
| `canvas.selection.group` | Group | 打组 | 打组 |
| `canvas.selection.merge_groups` | Merge groups | 合并分组 | 合并分组 |
| `canvas.selection.ungroup` | Ungroup | 解组 | 解组 |
| `canvas.selection.duplicate` | Duplicate | 创建副本 | 创建副本 |
| `canvas.selection.align_h` | Align horizontally | 水平排列 | 水平排列 |
| `canvas.selection.align_v` | Align vertically | 垂直排列 | 垂直排列 |
| `canvas.selection.align_grid` | Arrange in grid | 宫格排列 | 宫格排列 |
| `canvas.edge.disconnect` | Disconnect | 断开连接 | 断开连接 |
| `canvas.clipboard.image_copied` | Image copied | 已复制图片 | 已复制图片 |
| `canvas.drop.create_image` | Release to create image node | 松开以创建图像节点 | — |
| `canvas.drop.added` | Added to canvas | 已添加到画布 | — |
| `canvas.drop.unsupported` | This file type cannot be added to the canvas. | 该文件类型暂不支持导入画布。 | 该文件类型暂不支持导入画布 |

- **Tests**　`crates/ui/tests/canvas_panel.rs`: use `TestWindowExt` + `TestAppHarness` to verify zero `apply_canvas` during dragging and one `MoveNodes` commit on release, Alt-drag copy with same-batch undo, double-clicking the canvas opening B2, hovering a node updating `EdgePresentation` in O(degree) with the flow animation paused during viewport panning, dropping a dragged port on empty space listing only compatible nodes and connecting automatically, selection connect handle multi-source matching, expired clipboard tokens (`app.clipboard_expired`) and rejection across projects (`app.clipboard_project_mismatch`), system file drop and Escape cancel, arrange canvas and undo, and `WorkloadCounters::projection_runs == 0` during viewport zoom and pan.
- **Completion conditions**　`cargo test -p ui --test canvas_panel --locked` is fully green; check visuals against the B1/B2/C7/C9 light and dark prototype frames; run `cargo run -p ui --release --example canvas_bench -- --nodes 1000 --edges 3000 --bench --check-budget` in a real window and confirm pan/zoom/drag and fit p95 ≤ 16.7 ms, p99 ≤ 33 ms, first frame on open ≤ 500 ms, per-command projection ≤ 2 ms and select-all ≤ 50 ms.

---

### UI-14 Document panel (C1–C3, C8, C10, C11), open with and project full-text search and replace

- **Purpose**　Implement tri-state editing (rich text / source / preview) for project documents (supporting all 4 text encodings of `app`, 400 ms autosave, re-read on focus, save conflicts and second confirmation overwrite, open with for file extensions) plus project full-text search and the stoppable diff replace panel (⌘⇧F).
- **Prerequisites**　Wave 3c; real persistence depends on [app U5](app.md#u5-document-sessions) and [app U10](app.md#u10-project-full-text-search-and-replace). Read `master:apps/web/src/pages/workspace/panels/document/{index.vue,documentSession.ts,components/{extView,openWithDialog,workspaceSearch}.vue}` and `library/rich-text/src/contracts.rs`. Compare against prototype frames: C1 `39:16243`/`39:22058`, C2 `39:16476`/`39:22193`, C3 `39:16801`/`39:22445`, C8 `41:28714`/`41:29913`, C10 `41:31146`/`41:31743`, C11 `41:31999`/`41:32315`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/document/panel.rs` | Modify | `DocumentPanel` (rich text/source/preview tri-state shared buffer, 400 ms autosave, re-read on focus, C3/C8 conflicts and overwrite confirmation, C10/C11 hints, background outline extraction, `open_with_dialog`) |
| `crates/ui/src/workspace/search.rs` | Modify | `ProjectSearchPanel` (⌘⇧F: `search_project_text`, `replace_project_text`, `DiffState` diff preview, stoppable per-file replace) |
| `crates/ui/locales/document.yml` | Modify | Document tri-state toolbar, encoding labels, conflicts C3/C8, notifications C10/C11, open with and project full-text search and replace entries |
| `crates/ui/tests/document_and_search.rs` | Create | Tri-state shared buffer switching, 4 encodings display and save, > 20 MiB or binary rejection, automatic `UnsupportedStructure` fallback to source, C3 four buttons and C8 second confirmation, external modification automatic reload/banner, open with writing `documentExtensions`, full-text search caps and cancellation, replace diff preview and stopping midway |

- **Interface**

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentViewMode {
    RichText,
    Source,
    Preview,
}

pub struct DocumentPanel { }
impl DocumentPanel {
    pub fn open(
        path: app::WorkspacePath,
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
    pub fn flush_save(&mut self, cx: &mut gpui_kit::Context<Self>) -> gpui_kit::Task<Result<(), app::AppError>>;
    pub fn reveal_line_column(&mut self, line: usize, column: usize, cx: &mut gpui_kit::Context<Self>);
}

pub struct ProjectSearchPanel { }
```

- **Steps**
  1. When opening a document, first check that a `.json` is not a canvas, and call `open_document(path)` for a `DocumentView` (`id`, `text`, `encoding: TextEncoding::{Utf8, Utf8Bom, Utf16Le, Utf16Be}`, `revision`); if `app.unsupported_text_encoding` or `workspace.file_too_large` is returned, show an explicit error state without modifying the original file.
  2. The three states share the same in-memory text and `FileRevision`:
     - Rich text (C1): `RichTextEditor::open`, with a toolbar containing body/headings 1–3, bold, italic, list, link, insert asset…; listen to `EditorEvent::{Changed, LinkActivated, ImageRequested, PasteRequested}`, validate images through `project_file_source` and then `provide_image`, and show a placeholder for rejected paths and remote URLs; on `EditError::UnsupportedStructure`, switch to source automatically and show a one-time hint.
     - Source (C2): the GPUI Kit `Editor` (with `syntect` Markdown highlighting, line numbers, wrap toggle, ⌘F find and replace, and a bottom encoding label showing the real `TextEncoding`).
     - Preview: `TextViewState::markdown` with `TextView::image_source` and `TextView::on_link_click` (through `open_url`).
  3. 400 ms trailing autosave (controlled by `ui.document.autosave`, on by default), ⌘S manual save (the C10 "saved" hint only appears on explicit trigger or recovery, not spamming), and re-checking disk changes for clean tabs when the window gains focus or the tab becomes visible again (at most 2 concurrent reads). After editing stops for 300 ms, extract Markdown headings in the background to update the outline.
  4. Conflicts and external changes: the C3 dialog ("Cancel", "Reload", "Save copy…", "Overwrite…") → "Overwrite…" goes to the C8 second `AlertDialog` confirmation; an external modification while clean reloads automatically and shows C11 "Loaded version from disk", while a dirty document shows a top inline banner "The file on disk has been modified" + "Reload from disk"; `DocumentReloaded` updates the `DocumentId`.
  5. Implement `open_with_dialog`: read and write the `documentExtensions` setting key, list candidate file extensions (single choice, "Always use for this file type" checked by default), and open directly when there is a single candidate or a default is already set.
  6. Implement `ProjectSearchPanel` (⌘⇧F): a literal search box, case-sensitivity toggle, replace box and "Search", "Cancel", "Preview replace" buttons. Call `search_project_text`: show checkboxes grouped by file, "line:column" and snippets, show hit limit hints (1000 files / 1000 folders / 20 MiB / 500 hits) and the first 5 `TextSearchReadError`s; clicking a hit calls `reveal_line_column` to navigate. "Preview replace" renders the −/+ diff of selected files with the GPUI Kit `DiffState` (annotating over-limit files as excluded from replace), and after confirmation calls `replace_project_text` with a "Stop remaining" button, reporting per-file `ReplaceFileOutcome` (replaced / content mismatch / revision conflict / failed / not processed).
- **Cautions and pitfalls**
  - Switching rich text / source / preview does not trigger a disk save, but must synchronize the in-memory buffer without losing edits.
  - `open_document` natively supports all 4 `TextEncoding`s; never mislabel UTF-16 files as read-only or unsupported.
- **Logging**　Log `logging::debug!(action = "document.save" | "document.search" | "document.replace", encoding = ?enc, files_count)`; never log search terms, replacement text, document body or file paths.
- **i18n**　Fill in `crates/ui/locales/document.yml`:

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `doc.mode.rich` | Rich text | 富文本 | 富文本 |
| `doc.mode.source` | Source | 原文 | 原文 |
| `doc.mode.preview` | Preview | 预览 | — |
| `doc.action.save` | Save | 保存 | 保存 |
| `doc.action.insert_asset` | Insert asset… | 插入素材… | — |
| `doc.status.saved` | Saved | 已保存 | — |
| `doc.status.disk_loaded` | Loaded version from disk | 磁盘版本已载入 | 载入磁盘版本 |
| `doc.conflict.title` | "%{name}" changed elsewhere | “%{name}”已在其他地方修改 | — |
| `doc.conflict.reload` | Reload | 重新加载 | 载入磁盘版本 |
| `doc.conflict.save_copy` | Save copy… | 保存副本… | 另存副本 |
| `doc.conflict.overwrite` | Overwrite… | 覆盖… | — |
| `doc.overwrite.title` | Overwrite "%{name}" on disk? | 覆盖“%{name}”的磁盘版本？ | — |
| `doc.overwrite.confirm` | Overwrite | 覆盖 | — |
| `doc.open_with.title` | Choose how to open | 选择打开方式 | 选择打开方式 |
| `doc.open_with.set_default` | Always use for this file type | 对此类文件设为默认 | 对此类文件设为默认 |
| `doc.search.title` | Workspace search | 工作区全文搜索 | 工作区全文搜索 |
| `doc.search.query_placeholder` | Search text (literal match) | 查找文本（字面匹配） | 查找文本（字面匹配） |
| `doc.search.case_sensitive` | Match case | 区分大小写 | 区分大小写 |
| `doc.search.replace_placeholder` | Replace with (empty to delete) | 替换为（留空表示删除） | 替换为（留空表示删除） |
| `doc.search.preview_replace` | Preview replace | 预览替换 | 预览替换 |
| `doc.search.confirm_replace` | Replace selected files | 确认替换勾选文件 | 确认替换勾选文件 |
| `doc.search.stop_replace` | Stop remaining | 停止后续替换 | 停止后续替换 |
| `doc.search.over_cap_excluded` | Matches in this file exceed the display limit and are excluded from replace. | 此文件的匹配超过本次展示限制，暂不参与替换。 | 此文件的匹配超过本次展示限制，暂不参与替换。 |

- **Tests**　`crates/ui/tests/document_and_search.rs`: cover rich text/source/preview shared buffer switching, UTF-8 BOM and UTF-16 LE round trips preserving encoding, binary/over-20-MiB rejection, the C3 four buttons and C8 second confirmation, automatic loading of external modifications when clean (C11) and the banner when dirty, remote images rendering placeholders in preview and rich text, full-text search cancellation returning partial results, replace `Diff` preview and stopping midway preserving completed files.
- **Completion conditions**　`cargo test -p ui --test document_and_search --locked` is fully green; check visuals against all 12 light and dark prototype frames C1/C2/C3/C8/C10/C11.

---

### UI-15a Session transcript model (`TranscriptModel`) and the million-character streaming benchmark

- **Purpose**　Implement the core data and virtualization model `TranscriptModel` targeting **1,000,000-character sessions + 6000 characters/second streaming rendering**: 8 KB Markdown block boundary splitting, tail `TextViewState::push_str` and `MessageScrollerState::remeasure_items`, per-frame coalesced refresh buffering, background pre-parse `splice` preserving anchors, `window.rem_size()` invalidation, and the `chat_bench` real-window benchmark.
- **Prerequisites**　Wave 3c, `UI-P`; read `master:apps/web/src/components/agent/{replyStream.ts,conversation/messageList.vue}`, `master:apps/web/src/components/messageMarkdown.vue`, and `gpui-component-0.12.0/src/message_scroller.rs`, `gpui-base-0.12.0/src/text/{state.rs,stream_fade.rs}`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/agent/transcript.rs` | Modify | `TranscriptModel`, `TranscriptRow`, `split_markdown_chunks` (8 KB block boundaries that do not split code fences + link definitions hoisted to the front), frame-coalesced stream buffer, unhighlighted streaming tail + single `syntect` coloring on seal, `MessageScroller::with_bottom_fade` assembly, 512-image natural size cache, background pre-parse `splice`, `rem_size` invalidation |
| `crates/ui/examples/chat_bench.rs` | Modify | Wire the real `TranscriptModel`, `MessageScroller` and a minimal standalone `InputState` entity inside the example (not depending on wave 4b's `UI-15b`), driving 1,000,000-character streaming (6000 characters/second + 300,000-character reply + 100,000 characters of thinking + 50 large tool cards) + scrolling + key-to-paint benchmarks |
| `crates/ui/tests/agent_transcript.rs` | Create | 8 KB chunk boundaries (including code fences and reference links), million-character streaming refreshing only 1 row of workload counts per frame, composer keypresses causing zero session entity notifications, collapsed thinking cards not building full text rows, streaming tail disabling `syntect` and switching to highlighted rendering after seal, opening a million-character snapshot with background pre-parse `splice` not jumping anchors, `rem_size` changes triggering `remeasure` |

- **Interface**

```rust
pub const MARKDOWN_CHUNK_BYTES: usize = 8 * 1024;
pub const TAIL_FOLLOW_THRESHOLD_PX: f32 = 48.0;
pub const IMAGE_SIZE_CACHE_CAPACITY: usize = 512;

pub enum TranscriptRow {
    Welcome,
    UserMessage { entry_id: gpui_kit::SharedString, view: app::UserMessageView, steered: bool, from_automation: bool },
    AssistantChunk { entry_id: gpui_kit::SharedString, chunk_ix: usize, text_view: gpui_kit::Entity<gpui_kit::base::text::TextViewState>, sealed: bool },
    ThinkingCard { entry_id: gpui_kit::SharedString, elapsed_tenths: u32, streaming: bool, expanded: bool, tail_preview: gpui_kit::SharedString, full_text: std::sync::Arc<str> },
    ThinkingExpandedChunk { entry_id: gpui_kit::SharedString, chunk_ix: usize, text_view: gpui_kit::Entity<gpui_kit::base::text::TextViewState> },
    ToolCall { entry_id: gpui_kit::SharedString, tool: app::ToolCallView, expanded: bool },
    BrowserTurn { turn_id: gpui_kit::SharedString, calls: Vec<app::ToolCallView> },
    CommandCall { entry_id: gpui_kit::SharedString, command: gpui_kit::SharedString, cwd: gpui_kit::SharedString, unsandboxed: bool, tail_lines: Vec<gpui_kit::SharedString>, total_lines: usize },
    Approval { id: app::ApprovalId, expired: bool },
    Question { id: app::QuestionId },
    PlanChecklist { checklist: app::Checklist },
    SubAgent { view: app::SubAgentView },
    StatusNotice { code: gpui_kit::SharedString, retryable: bool },
}

pub fn split_markdown_chunks(source: &str, max_bytes: usize) -> Vec<String>;

pub struct TranscriptModel { }
impl TranscriptModel {
    pub fn new(
        counters: std::sync::Arc<crate::perf::WorkloadCounters>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
    pub fn load_snapshot_background(&mut self, snapshot: app::SessionSnapshot, cx: &mut gpui_kit::Context<Self>);
    pub fn push_stream_event(&mut self, event: app::AgentEvent, cx: &mut gpui_kit::Context<Self>);
    pub fn flush_frame(&mut self, cx: &mut gpui_kit::Context<Self>);
    pub fn toggle_thinking(&mut self, entry_id: &str, cx: &mut gpui_kit::Context<Self>);
    pub fn scroller(&self) -> &gpui_kit::Entity<gpui_kit::component::message_scroller::MessageScrollerState>;
    pub fn unread_while_scrolled_up(&self) -> usize;
    pub fn jump_to_latest(&mut self, cx: &mut gpui_kit::Context<Self>);
}
```

- **Steps**
  1. Implement the pure function `split_markdown_chunks(source, 8192)`: scan Markdown top-level block boundaries (blank lines, headings, lists, tables) and track fence state (```` ``` ```` / `~~~`) so that it never splits inside a code fence; extract all reference-style link definitions (`[id]: url`) in the document and hoist them to the front of each chunk; verify that chunked `push_str` matches the rendering of the whole text through `markdown`.
  2. Implement the frame-coalesced buffer: `push_stream_event` writes `Text` / `Thinking` / `CommandOutput` deltas into a pending-refresh buffer, calling `flush_frame` at most once per frame through `cx.on_next_frame` or a timer:
     - Assistant text: append to the current unsealed tail block's `TextViewState::push_str` (the tail renders with `gpui_kit::base::text::TextView::new(&state).code_block_highlighter(|_| Vec::new()).motion(TextViewMotion::default().with_stream_fade(Duration::from_millis(280)).with_stream_fade_stagger(Duration::from_millis(10)))`, automatically disabling the fade when `cx.reduce_motion()` is on); if the block exceeds `MARKDOWN_CHUNK_BYTES` and has reached a block boundary, mark it `sealed = true` and use `MessageScrollerState::append(1, cx)` to add the next tail block; call `remeasure_items(last..last + 1, cx)` only for the changed single row, and sealed rows are never re-laid-out.
     - Thinking deltas: during streaming update only `elapsed_tenths` and the last 3 lines of plain-text preview without creating a `TextViewState`; collapse automatically when thinking ends or the body/tools start; only when the user calls `toggle_thinking` to expand, split in the background and insert `ThinkingExpandedChunk` rows through `splice`, removing them when collapsed.
     - Command output: an inline ring buffer keeps only the last 200 lines, and the full line list is stored in memory in append-only chunks for the slide-over panel's virtual list to read.
  3. Background pre-parse and anchor preservation: when `load_snapshot_background` receives a 1,000,000-character `SessionSnapshot`, it first parses the last screen (about 15 rows) in the background and renders it immediately (≤ 300 ms), and when the remaining history rows are split and parsed in the background, inserts them through `MessageScrollerState::splice(0..0, prefix_count, cx)`, keeping the current scroll anchor and visible content from jumping.
  4. Code block highlighting, bottom fade and image size caching: the active streaming tail (`sealed == false`) skips `syntect` through `gpui_kit::base::text::TextView::code_block_highlighter(|_| Vec::new())`, eliminating repeated per-frame coloring during 6000 characters/second streaming; once a block is sealed (`sealed == true`) or streaming ends, switch back to `gpui_kit::component::text::TextView::new(&state)` to reuse the `syntect` backend that `gpui-component` installs automatically (`gpui-base` caches highlight styles per block on `CodeBlock`, coloring each ≤ 8 KB block at most once, with no new third-party dependency). The scrolling container mounts `MessageScroller::with_bottom_fade(colors.surface.panel)` to softly blend into the composer edge. `TextView::image_source` rejects unauthorized remote URIs (outputting a placeholder), caches the natural size of the most recent 512 images to reserve height and prevent reflow, and images that are still unclosed during streaming stay lazy and are not loaded.
  5. Subscribe to `UiPreferences::rem_revision`: when `ui.fontScale` changes, call `TextViewState::invalidate_inline_layout` on visible/built views and call `MessageScrollerState::remeasure(cx)`.
  6. Wire `crates/ui/examples/chat_bench.rs` (with the minimal standalone `InputState` input entity) to run the million-character streaming + scrolling + separate composer key latency benchmarks and assert the budget.
- **Cautions and pitfalls**
  - `TranscriptModel` never holds composer state; streaming `flush_frame` notifies only `TranscriptModel` and never the `Composer` entity.
  - When `MessageScrollerState::is_scrolled_up()` is true (more than 48 px from the bottom), stop tail following and accumulate `unread_while_scrolled_up`; sending a new message or clicking "Jump to latest" calls `scroll_to_end`.
- **Logging**　Log per-frame refresh with `logging::trace!(flushed_bytes, remeasured_rows, "transcript frame flushed")`; log the first screen completion when opening a large session with `logging::debug!(total_chars, first_paint_ms, "session transcript loaded")`, without message content.
- **i18n**　This task is a pure transcript model; all card and button copy belongs to `agent.yml` in `UI-15b`.
- **Tests**　`crates/ui/tests/agent_transcript.rs`: load the `UI-P` million-character fixture and assert:
  - `split_markdown_chunks` does not split code fences and preserves reference links;
  - simulating 120 frames of 6000 characters/second streaming: `transcript_rows_remeasured <= transcript_flushes` (at most 1 row refreshed per frame) and `composer_notifies == 0`;
  - a 100,000-character thinking card in the collapsed state constructs zero `TextViewState`s, and inserts virtualized chunks correctly after expanding;
  - the first screen of a million-character snapshot is ready in < 300 ms, and the visible last-row anchor is unchanged after `splice`ing history;
  - changing `ui.fontScale` triggers `remeasure`.
- **Completion conditions**　`cargo test -p ui --test agent_transcript --locked` is fully green; run `cargo run -p ui --release --example chat_bench -- --chars 1000000 --rate 6000 --bench --check-budget` in a real window and confirm streaming frame time p95 ≤ 16.7 ms, composer key-to-paint p95 ≤ 16.7 ms, open to last screen visible ≤ 300 ms and scrolling p95 ≤ 16.7 ms.

---

### UI-16 Global asset library and image viewer (C4, C5, C7, C9)

- **Purpose**　Implement the home page global asset library (C4: folder tree, type filter counts, virtual grid, multi-select numbering, detail column, import and management), the fullscreen image viewer (C5), the "Save to asset library" dialog and the complete asset loop of dragging into the canvas (C7) and the add notification (C9).
- **Prerequisites**　Wave 3c; real persistence depends on [app U7](app.md#u7-global-asset-library-and-canvas-asset-conversion). Read `master:apps/web/src/pages/home/pages/assets/index.vue` and `master:apps/web/src/pages/workspace/panels/canvas/components/{assetLibrary,assetBrowser}.vue`. Compare against prototype frames: C4 `39:17051`/`39:22712`, C5 `39:17346`/`39:22876`, C7 `39:19456`/`39:23245`, C9 `41:30805`/`41:31402`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/home/assets.rs` | Modify | `AssetLibraryView` (the complete C4 page, the compact left-column asset browser reuse view, multi-select numbering mode, "Save to asset library" dialog) |
| `crates/ui/src/home/asset_viewer.rs` | Modify | `open_image_viewer` (C5 fullscreen image viewer) and the `open_video_viewer` shell (degradation hint + "Show in Finder" before `media` is wired) |
| `crates/ui/locales/assets.yml` | Modify | C4/C5/C6 placeholders, filter counts, context menus, save to asset library and permanent delete confirmation entries |
| `crates/ui/tests/assets.rs` | Create | List paging and `workspace.stale_cursor` re-query, import and cancel, folder creation/rename/move-into-self rejection, delete confirmation with cancel not calling `app`, C5 zoom/pan/←→/Escape, add to canvas and undo |

- **Interface**

```rust
pub struct AssetLibraryView { }
impl AssetLibraryView {
    pub fn new_page(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        thumbnails: gpui_kit::Entity<crate::canvas::node_card::ThumbnailCache>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
    pub fn new_sidebar_browser(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        thumbnails: gpui_kit::Entity<crate::canvas::node_card::ThumbnailCache>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
}

pub fn open_image_viewer(
    items: Vec<app::AssetFileSource>,
    initial_ix: usize,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
);

pub fn open_save_to_assets_dialog(
    canvas: app::CanvasId,
    nodes: Vec<app::NodeId>,
    app_state: gpui_kit::Entity<crate::state::AppState>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
);
```

- **Steps**
  1. C4 three-column layout (`h_flex().items_stretch().size_full()`): left column folder tree (default expansion follows `general.assetFoldersExpanded`); middle column toolbar ("New folder…", "Import assets…" multi-select ≤ 100 MB through `import_assets`), search, type filter chips (All / Images / Videos / Audio / Documents / 3D / Other, with counts), sort (`AssetSort::{ModifiedNewest, Name, Size}`), breadcrumbs and "n items", and the virtualized grid (`Asset/GridItem` reusing `ThumbnailCache`, requesting only visible items plus one screen before and after); right column detail panel (preview, "Preview…", "Add to canvas", type, dimensions, size, source, location, and a bottom hint "Drag assets onto an open canvas").
  2. Paging and cursors: with a query term, scrolling to the bottom automatically continues with `list_assets`, and `workspace.stale_cursor` automatically returns to the first page and re-queries; without a query term, a single directory returns at most 5000 items and shows a truncation hint. In multi-select mode, grid item corners show the selection number, and the bottom shows "n selected / Cancel / OK".
  3. Context menu: preview, add to canvas (`add_asset_to_canvas(canvas, vec![asset], position)` → C9 notification with "Undo"), move to…, show in Finder (`FileManager::reveal`), rename (`rename_asset`), delete (an `AlertDialog` naming the name and "permanently delete" / for folders "including all contents", calling `delete_asset` on confirmation and not calling `app` on cancel).
  4. C5 image viewer: based on a fullscreen `Dialog` (entering and exiting through `motion.rs` `Presence`, layering `colors.surface.scrim` and the `Elevation::Popover` control bar) showing "1 / n", close, ← / → switching, − / percentage / + / fit zoom, drag panning, wheel zoom, Escape closing and returning focus; before `UI-22` wires C6, the video viewer shows "Video preview is unavailable" and "Show in Finder".
  5. Implement `open_save_to_assets_dialog`: file name input, multi-output node selection (passed through `SaveToAssets::with_output_id`) and target folder tree, submitting by calling `save_selection_to_assets`.
- **Cautions and pitfalls**
  - Thumbnails that leave the visible area plus one screen before and after are immediately removed from `ThumbnailCache::mark_visible` to cancel queued decoding.
  - Deleting a folder must pass `recursive = true`, and the confirmation copy must explicitly say "and all its contents".
- **Logging**　Log `logging::debug!(action = "assets.import" | "assets.delete" | "assets.add_to_canvas", count)`, without file names or paths.
- **i18n**　Fill in `crates/ui/locales/assets.yml`:

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `assets.title` | Asset library | 素材库 | 素材库 |
| `assets.action.new_folder` | New folder… | 新建文件夹… | 新建文件夹 |
| `assets.action.import` | Import assets… | 导入素材… | 本地上传 |
| `assets.action.preview` | Preview… | 预览… | — |
| `assets.action.add_to_canvas` | Add to canvas | 添加到画布 | 插入到画布 |
| `assets.action.move_to` | Move to… | 移动到… | 移动到 |
| `assets.filter.all` | All | 全部 | 全部 |
| `assets.filter.image` | Images | 图像 | 图片 |
| `assets.filter.video` | Videos | 视频 | 视频 |
| `assets.filter.audio` | Audio | 音频 | 音频 |
| `assets.filter.document` | Documents | 文档 | 文档 |
| `assets.filter.model3d` | 3D | 3D | — |
| `assets.filter.other` | Other | 其他 | 其他 |
| `assets.detail.drag_hint` | Drag assets onto an open canvas | 可将素材拖入已打开的画布 | — |
| `assets.save_dialog.title` | Save to asset library | 保存到素材库 | 保存到素材库 |
| `assets.viewer.prev` | Previous | 上一项 | — |
| `assets.viewer.next` | Next | 下一项 | — |
| `assets.viewer.video_unavailable` | Video preview is unavailable. | 无法预览此视频。 | — |
| `assets.delete.title` | Permanently delete "%{name}"? | 永久删除“%{name}”？ | 确定删除文件“{0}”？此操作无法撤销。 |
| `assets.delete.folder_body` | This permanently deletes the folder and everything in it. | 这将永久删除该文件夹及其中的全部内容。 | 确定删除文件夹“{0}”及其全部内容？此操作无法撤销。 |

- **Tests**　`crates/ui/tests/assets.rs`: cover import and cancel, creating and renaming folders, moving into one's own subtree showing `app.asset_move_into_self`, delete confirmation with cancel not calling `delete_asset`, adding to canvas showing C9 and clicking "Undo", and C5 viewer ←/→/zoom/Escape closing and returning focus.
- **Completion conditions**　`cargo test -p ui --test assets --locked` is fully green; check visuals against the C4/C5 light and dark prototype frames.

---

### UI-17 Canvas run orchestration, generation nodes, cost confirmation and results needing check (B3)

- **Purpose**　Implement the canvas run orchestration entries (entire canvas / run from here / this node only), the 4 generation node views (image generation, video generation, audio generation, text generation), reference order `data.referenceOrder` and `{{ref N}}`, pre-generation price labels and the cost reminder dialog (`ApprovalRequest::GenerationCost`), image/video history (20/page), results needing check (B3) and the resume flow.
- **Prerequisites**　Wave 3c; real runs and quoting depend on [app U8](app.md#u8-canvas-run-orchestration-quoting-and-cost-confirmation). Read `master:packages/nodeShared/src/{useNodeGeneration.ts,useNodeReferences.ts,components/mediaHistory.vue}`, `master:packages/nodes/{imageGenerationNode,videoGenerationNode,audioGenerationNode,textNode}/src/index.vue` and `master:apps/web/src/components/generationCostDialog.vue`. Compare against prototype frames: B1 `34:14284`/`39:20219`, B3 `41:29511`/`41:30359`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/canvas/nodes/generation.rs` | Modify | The 4 generation node views (parameter panel, reference card dragging with `Alt+←/→`, `{{ref N}}` and `@` reference menus, price labels, send/stop/resume tasks), `open_media_history_dialog` (20/page + set as current result), `open_generation_cost_dialog` (`ApprovalRequest::GenerationCost`), B3 results needing check and the "Explain with AI" error notice |
| `crates/ui/locales/canvas_nodes.yml` | Modify | Append generation node parameters, the 6 video modes and `retake`, history, quote labels, cost reminder dialog, B3 results needing check and AI explanation entries (wave 4a comes after `UI-12`'s wave 3b, so there is no concurrent conflict) |
| `crates/ui/tests/canvas_generation.rs` | Create | Three `RunScope` runs and stops, cycle rejection (`app.canvas_cycle`), quote labels and disabled while loading, cost reminder dialog editing the threshold/do not remind again/cancel/continue, B3 results needing check clicking "Check task status" calling `resume_generation`, history paging and switching the current result, reference order adjustment |

- **Interface**

```rust
pub fn trigger_canvas_run(
    canvas: app::CanvasId,
    scope: app::RunScope,
    app_state: gpui_kit::Entity<crate::state::AppState>,
    cx: &mut gpui_kit::App,
);

pub fn open_generation_cost_dialog(
    approval_id: app::ApprovalId,
    canvas: app::CanvasId,
    node: app::NodeId,
    provider: String,
    total: f64,
    price: String,
    reminder: app::CostReminder,
    app_state: gpui_kit::Entity<crate::state::AppState>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
);

pub fn open_media_history_dialog(
    canvas: app::CanvasId,
    node: app::NodeId,
    media_type: app::MediaType,
    app_state: gpui_kit::Entity<crate::state::AppState>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
);
```

- **Steps**
  1. Wire the run entries: the title bar "Run" = `run_canvas(canvas, RunScope::All)`, the selection toolbar and node context menu "This node only" = `RunScope::Node(id)`, "Run from here" = `RunScope::Downstream(id)`; while running "Run" becomes "Stop" and calls `TaskHandle::cancel()`. Listen to `AppStateEvent::NodeRunBatchUpdated` to refresh `CanvasProjection::apply_run_states` in batches.
  2. Implement reference management and the prompt editor: show upstream reference cards (ordered by `ReferenceIndex::ordered_references`), support dragging or `Alt+←/→` to adjust and write `data.referenceOrder`; the prompt editor supports inserting `{{ref N}}` chips, and typing `@` opens a three-level menu (reference mentions / asset mentions / global asset library, automatically creating an edge when a node or asset is selected); empty references show `app.node_input_missing`.
  3. Implement the bottom parameter panels and model selection of the 4 generation nodes (remembering the last choice per media type):
     - Image generation: resolution, aspect ratio, count, dynamic rule form, history;
     - Video generation: 6 generation modes (text to video / single image reference / first and last frames required / optional last frame / optional first frame / mixed reference, switching automatically with connected references) + the `retake` clip retake track (≤ 5 segments, 4–30 seconds each), duration, resolution, aspect ratio, generate audio toggle, history;
     - Audio generation: language (Chinese/English), sample rate (8k–48k), output format (wav/mp3/pcm/ogg_opus);
     - Text generation: text model and reasoning tier, streaming write to `assets/<id>/content.md` (no cost dialog).
  4. Price labels and cost confirmation: after parameter or reference changes, debounce a call to `quote_generation(request, false)` showing "Estimating…", "Display price" or "Price unavailable"; disable submission while the reminder is on and the quote is loading. On `ApprovalRequest::GenerationCost`, open the cost reminder dialog (estimated cost, inline editing of a reminder value ≥ 0 writing `MediaProviderChange::SetCostReminder`, the checkbox "Don't remind for this provider", "Cancel" returning `Deny` and "Continue" returning `Approve`).
  5. **B3 results needing check and failure handling**: when a node enters `NodeRunState::ResultUnknown { task, error }`, show the warning tag "Needs check" and the copy "It is not confirmed whether the provider received the request." with "Check task status" / "Resume task" buttons calling `resume_generation(task)`; node failure notifications carry "Error details" and "Explain with AI" (using a configured text model to explain the error) plus "Retry".
  6. Implement the image and video "History" dialogs: show thumbnails and the "Current" tag for 20 items per page under `assets/<id>`, and clicking "Set as current" updates the node output.
- **Cautions and pitfalls**
  - Multiple cost confirmations for the same provider must pop up strictly in order; after the previous confirmation modifies `CostReminder`, submit `apply_media_provider_settings` before answering `answer_approval`.
  - The results-needing-check state must never re-issue a generation request automatically; it must go through `resume_generation` only when the user explicitly clicks "Check task status".
- **Logging**　Log `logging::info!(action = "canvas.run", scope = ?scope)` and `logging::debug!(action = "canvas.cost_approval", decision = "approve" | "deny")`, without prompts or model keys.
- **i18n**　Append to `crates/ui/locales/canvas_nodes.yml`:

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `node.run.waiting` | Waiting | 等待 | — |
| `node.run.running` | Running | 运行中 | — |
| `node.run.generating_progress` | Generating %{done}/%{total} | 生成中 %{done}/%{total} | — |
| `node.run.result_unknown` | Needs check | 结果待核对 | — |
| `node.run.result_unknown_body` | It is not confirmed whether the provider received the request. | 供应商是否收到请求尚未确认。 | 上次生成结果未知，可能已接单或扣费；重新生成前请先核对供应商任务。 |
| `node.run.check_status` | Check task status | 核对任务状态 | 复查任务 |
| `node.run.stop` | Stop | 停止生成 | 停止生成 |
| `node.quote.loading` | Estimating… | 正在估价… | 正在估价… |
| `node.quote.unavailable` | Price unavailable | 无法计算价格 | 无法计算价格 |
| `node.cost.title` | %{provider} cost reminder | %{provider} 费用提醒 | {0} 费用提醒 |
| `node.cost.estimated` | Estimated cost for this generation | 本次生成预计费用 | 本次图片生成预计费用 |
| `node.cost.threshold` | Remind when estimate exceeds %{amount} | 单次报价超过 %{amount} 时提醒 | 单次报价超过 {0} 时提醒 |
| `node.cost.disable_provider` | Don't remind for this provider | 不再提醒此供应商 | 不再提醒此供应商 |
| `node.cost.continue` | Continue | 继续生成 | 继续生成 |
| `node.history.title` | Generation history | 历史记录 | 历史记录 |
| `node.history.current` | Current | 当前结果 | 当前结果 |
| `node.history.set_current` | Set as current | 设为当前结果 | 设为当前结果 |
| `node.error.ai_explain` | Explain with AI | AI 解释 | AI 解释 |

- **Tests**　`crates/ui/tests/canvas_generation.rs`: use `ScriptedMediaProvider` + `ScriptedTextProvider` to verify the three scope runs and cancellation, cycle errors `app.canvas_cycle`, quote loading disabling and price display, cost confirmation triggered above the threshold (changing the threshold / don't remind again / denying cancels the node and blocks downstream / approving submits), B3 results needing check display and clicking "Check task status" calling `resume_generation`, and history switching the current result.
- **Completion conditions**　`cargo test -p ui --test canvas_generation --locked` is fully green; check visuals against the B1/B3 light and dark prototype frames.

---

### UI-18 Settings shell, appearance (D4), general, personalization, developer and about

- **Purpose**　Implement the full-page settings shell (sidebar back + 10 section navigation) and the 6 settings sections: appearance (D4 with `ui.fontScale` live scaling and preview), general (language, notifications, edge coloring and animation, canvas shortcut recording/manual entry, 3-level node menu editor, default open with), personalization (Openflow instructions and local memory), developer and about.
- **Prerequisites**　Wave 3c; personalization reads and writes depend on [app U11](app.md#u11-personalization-documents-local-memory-and-node-tool-permissions). Read `master:apps/web/src/components/settings/panels/{general/*,personalization/*,developer/*,about/*}` and `master:apps/web/src/stores/settings.ts`. Compare against prototype frames: D4 `39:18279`/`39:20508`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/settings/shell_and_general.rs` | Modify | `SettingsShell`, `AppearancePage` (D4), `GeneralPage` (including `ShortcutRecorder`, `NodeMenuEditor`, `DefaultOpenWithDialog`), `PersonalizationPage`, `DeveloperPage`, `AboutPage` |
| `crates/ui/locales/settings_general.yml` | Modify | Settings sidebar 10-section titles, D4 appearance, general (including the 22 default canvas shortcut names and validation errors), personalization, developer and about entries |
| `crates/ui/tests/settings_general.rs` | Create | Sidebar section switching with no fake loading, D4 appearance switching and `ui.fontScale` updating `rem` in real time, restore defaults preserving language and startup animation, shortcut recording/conflict validation/manual mode, 3-level node menu editing, personalization 20000-character revision conflict preserving the draft and delete memory confirmation, developer gate and system prompt placeholder validation |

- **Interface**

```rust
pub struct SettingsShell { }
impl SettingsShell {
    pub fn new(
        initial_section: crate::shell::root::SettingsSection,
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
    pub fn select_section(&mut self, section: crate::shell::root::SettingsSection, cx: &mut gpui_kit::Context<Self>);
}
```

- **Steps**
  1. `SettingsShell`: the top of the left column is a "Back" `Button` + the title "Settings" + 10-section navigation (General, Text models, Media models, Appearance, Personalization, Connectors, Plugins, Developer, Logs & diagnostics, About), and the right side renders `SettingPage` / `SettingGroup` by section (ready sections display instantly, without rendering fake skeletons).
  2. **Appearance (D4)**: appearance mode (System / Light / Dark, `ToggleGroup` writing `["settings", "ui", "theme"]`), visual style (Precision / Tactile, `["settings", "ui", "theme_style"]`), palette (Graphite / Paper / Tide, `["settings", "ui", "theme_palette"]`), accent color override (6 preset swatches + `#rrggbb` validation, `["settings", "ui", "primaryColor"]`), startup animation toggle (`["settings", "ui", "startupAnimation"]`), interface scale slider (85%–125%, 5% steps, `["settings", "ui", "fontScale"]`, based on `style.font.size_md = 14 px`, i.e. 11.9–17.5 px, changing the `rem` baseline in real time through `UiPreferences::set_font_scale` and keeping it automatically after switching themes) and "Reset appearance" (resetting appearance while preserving `ui.language` and `ui.startupAnimation`), with a live scaled-down workspace preview on the right ("Precision · Graphite · Dark"). Theme and light/dark switching repaint in a single frame through `theme::install` (deliberately without a whole-window color fade, see `ui.md`). Collapsing settings groups and shortcut recording details are driven through `Transition` (180 ms `Easing::EaseOut`) progress into `MotionReveal::new`.
  3. **General**:
     - Language (`ui.language` switches instantly), Agent notifications toggle (`general.agentNotificationsEnabled`), asset library folders expanded by default (`general.assetFoldersExpanded`), edge animation toggle (`general.canvasEdgeAnimationEnabled`), edge highlight color (`general.canvasEdgeColorMode`: `none` / `theme` / `custom` + `general.canvasEdgeColor`).
     - **Canvas shortcuts**: mode switching (key recording / manual entry), restore defaults, a two-column grid (including read-only gesture rows: trackpad zoom / two-finger swipe / middle-button pan); recording mode suppresses IME composition and long-press repeats, Escape or focus loss cancels, long-press types accept only modifier keys and commit on release, a conflict with the same gesture type reports "Conflicts with \"X\". Choose another shortcut." and writes `general.canvasShortcuts.<action>`.
     - **Node menu editor**: up to 3 cascading levels (level 1/2/3), supporting drag reordering and moving in and out of groups, hidden toggles, aliases ≤ 40 characters, creating groups, removing groups while keeping children, and restoring defaults, writing `general.nodeMenu`.
     - **Default open with**: a dialog table reading and writing `documentExtensions`, clearable to "Choose automatically / Ask every time", with uninstalled extensions marked "(Unavailable)".
  4. **Personalization**:
     - Openflow instructions (`personalization_document(PersonalizationDocument::Agents)`): multiline editing ≤ 20,000 characters, character count, unsaved hint, "Reload" (confirm discarding changes) and "Save" (`save_personalization_document` with `PersonalizationRevision`, preserving the current draft and showing a hint on `app.conflict`).
     - Enable local memory toggle (`personalization.memoryEnabled`, on by default), a "View / edit local memory" dialog (`PersonalizationDocument::Memory`, showing "No local memory yet" when empty) and "Delete local memory" (an `AlertDialog` stating "This permanently deletes local memory shared across all workspaces. Openflow instructions will be kept.", calling `delete_local_memory` on confirmation and not calling `app` on cancel).
  5. **Developer**: a confirmation gate on first entry (stored in `ui.developer_unlocked` after confirmation); the Agent system prompt (`agentSystemPrompt`, which must validate that the `{{tools}}`, `{{guidelines}}` and `{{environment}}` placeholders are preserved, with "Restore defaults"); log level; "Open data directory" and "Open log directory" (`FileManager::reveal`); reset the first-run welcome state (`helloCompleted`); a manual local plugin installation entry (disabled with an explanation before `UI-23` is wired).
  6. **About**: logo, version number, Desktop tag, an external "GitHub repository" `Link` (through `open_url`), Apache-2.0 License, "Check for updates" (`.deb` shows a system package manager hint), the current data directory and "Show in Finder".
- **Cautions and pitfalls**
  - The GitHub repository in "About" is an external URL, so use `Link`; all toggles and operations inside settings pages use `Button`.
  - Revision conflicts (`app.conflict`) must never silently overwrite the user's draft; keep the draft and provide a re-read entry.
- **Logging**　Log `logging::debug!(section = ?section, "settings section opened")` and `logging::info!(action = "personalization.delete_memory")`; never log system prompts, instructions or local memory text.
- **i18n**　Fill in `crates/ui/locales/settings_general.yml`:

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `settings.title` | Settings | 设置 | 设置 |
| `settings.back` | Back | 返回 | 返回 |
| `settings.section.general` | General | 通用 | 通用设置 |
| `settings.section.text_models` | Text models | 文字模型 | 文本模型 |
| `settings.section.media_models` | Media models | 媒体模型 | 媒体模型 |
| `settings.section.appearance` | Appearance | 外观 | 外观模式 |
| `settings.section.personalization` | Personalization | 个性化 | 个性化 |
| `settings.section.connectors` | Connectors | 连接器 | MCP连接器 |
| `settings.section.plugins` | Plugins | 插件 | 插件 |
| `settings.section.developer` | Developer | 开发者 | 开发者选项 |
| `settings.section.logs` | Logs & diagnostics | 日志与诊断 | — |
| `settings.section.about` | About | 关于 | 关于 |
| `settings.appearance.mode` | Mode | 外观模式 | 外观模式 |
| `settings.appearance.style` | Style | 视觉风格 | — |
| `settings.appearance.palette` | Palette | 配色 | — |
| `settings.appearance.scale` | Interface scale | 界面缩放 | 界面缩放 |
| `settings.appearance.startup_anim` | Startup animation | 启动动画 | 启动动画 |
| `settings.appearance.preview` | Live preview | 实时预览 | — |
| `settings.appearance.reset` | Reset appearance | 恢复界面默认设置 | 恢复界面默认设置 |
| `settings.general.language` | Language | 语言 | 语言 |
| `settings.general.notifications` | Agent notifications | Agent 通知 | Agent 通知 |
| `settings.general.edge_color` | Connection highlight | 节点连线高亮颜色 | 节点连线高亮颜色 |
| `settings.general.shortcuts` | Canvas shortcuts | 画布快捷键 | 画布快捷键 |
| `settings.general.shortcut_conflict` | Conflicts with "%{other}". Choose another shortcut. | 与“%{other}”重复，请换一个快捷键。 | 与「X」重复，请换一个快捷键。 |
| `settings.general.node_menu` | Node menu | 节点菜单管理 | 节点菜单管理 |
| `settings.general.open_with` | Default handlers… | 默认打开方式… | 默认打开方式 |
| `settings.personalization.agents_title` | Openflow instructions | Openflow 说明 | — |
| `settings.personalization.memory_enabled` | Enable local memory | 启用本地记忆 | 启用本地记忆 |
| `settings.personalization.memory_empty` | No local memory yet | 暂无本地记忆 | 暂无本地记忆 |
| `settings.personalization.delete_memory_title` | Delete local memory? | 删除本地记忆？ | — |
| `settings.personalization.delete_memory_body` | This permanently deletes local memory shared across all workspaces. Openflow instructions will be kept. | 将删除所有工作区共用的本地记忆，此操作无法撤销。Openflow 说明会保留。 | 将删除所有工作区共用的本地记忆…此操作无法撤销。Openflow 说明会保留。 |
| `settings.developer.gate_title` | Enter developer options | 确认进入开发者选项 | 确认进入开发者选项 |
| `settings.developer.prompt_placeholder_err` | Must keep {{tools}}, {{guidelines}}, and {{environment}} placeholders. | 必须保留 {{tools}}、{{guidelines}} 与 {{environment}} 占位符。 | — |
| `settings.about.github` | GitHub repository | GitHub 仓库 | GitHub 仓库 |

- **Tests**　`crates/ui/tests/settings_general.rs`: verify appearance scaling at 85%/125% updates `cx.theme().font_size`, restoring defaults preserves `ui.language` and `ui.startupAnimation`, shortcut conflicts with the same gesture are blocked and IME composition is ignored, personalization revision conflicts preserve the user's draft, deleting local memory as not calling `delete_local_memory` on cancel and calling it after confirmation, the developer system prompt being rejected for saving when placeholders are missing, and clicking the GitHub external link entering `cx.opened_url()`.
- **Completion conditions**　`cargo test -p ui --test settings_general --locked` is fully green; check light and dark visuals against D4 `39:18279`/`39:20508`.

---

### UI-19 Text and media model settings (D1–D3, D10–D37)

- **Purpose**　Implement the two complete settings pages and dialogs for "Text models" and "Media models" (provider switch chips, model tables, detail columns, editing/adding providers and models, model discovery success/failure/cancel, custom request headers and reasoning tiers, media balance refresh, cost reminder configuration and confirmation of deleting legacy `.ts` providers).
- **Prerequisites**　Wave 3c; real persistence and balance/model discovery depend on [app U4](app.md#u4-providers-model-settings-and-balance-queries). Read `master:apps/web/src/components/settings/panels/{languageModel/*,mediaModel/*}`. Compare against prototype frames: D1–D3, D10–D12, D14–D16, D24, D27, D33, D37 (13 text model screens) and D13, D17–D23, D25–D26, D28–D32, D35–D36 (17 media model screens; the prototype has no D34), 60 dark/light frames in total.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/settings/models.rs` | Modify | `TextModelsPage`, `EditTextProviderDialog`, `ModelDiscoveryDialog`, `EditTextModelDialog`, `MediaModelsPage`, `ConfigureMediaProviderDialog`, `CostReminderDialog`, `LegacyProvidersList` |
| `crates/ui/locales/settings_models.yml` | Modify | All D1–D37 labels, table headers, validation errors, model discovery, balance, cost reminder and legacy `.ts` deletion confirmation entries |
| `crates/ui/tests/settings_models.rs` | Create | Provider add/edit/delete validation (ID/URL/request headers), model discovery success/failure (D10/D11)/cancel, the three model reasoning tier modes, media filtering by provider and type, configuring a provider and balance refresh, saving cost reminders, rejecting deletion of a legacy `.ts` with a mistyped file name / confirming deletion when typed correctly, revision conflict hints |

- **Interface**

```rust
pub struct TextModelsPage { }
pub struct MediaModelsPage { }
```

- **Steps**
  1. **Text models page (D1, D12, D15, D27)**: the top shows "n models", provider switch chips, "Add provider…" and "Edit provider…"; the virtualized `DataTable` (model, provider, context, max output, reasoning); the detail column on the right (model ID, provider, context window, max output, reasoning tier, "Edit model…").
  2. **Edit/add text provider dialog (D2, D10, D11, D33)**: Provider ID (regex `^[A-Za-z0-9][A-Za-z0-9._-]*$`, case-insensitively unique), display name, protocol (`Protocol::{OpenAiCompletions, OpenAiResponses, AnthropicMessages}`), Base URL (HTTP(S) without credentials/query/fragment), API key (password field, can be shown/hidden, left blank to keep the stored value or for local services without authentication), custom request headers (name is a unique HTTP token, value is Latin-1 without control characters). "Fetch models" calls `discover_text_models(draft)`: the button enters loading and supports cancellation; failure shows the D10 inline error and "Retry fetch"; success shows the D11 "Found n available models" virtual table with multi-select and "Add selected models (n)". Deleting a provider requires a second `AlertDialog` ("Delete provider \"X\" and all its models?").
  3. **Edit text model dialog (D3, D14, D24, D37)**: model ID (readonly when editing, unique and required when adding manually), display name, context window (positive integer), max output (positive integer), reasoning effort tier (inherit catalog / disabled / custom `off`–`max` API values per tier, with only `off` allowing an empty value). Saving calls `apply_text_provider_settings`, and on success shows D16 "Model settings saved".
  4. **Media models page (D13, D17–D23, D25, D28–D31)**: provider chips (All + each registered provider), media type chips (All / Images / Videos / Audio), "n models", model table (model, provider, type, status Ready / Setup needed), detail column on the right (model ID, provider, media type, supported inputs, connection status, balance shown through `media_balance(provider, false)` with "Refresh" using `fresh = true`, "Cost reminder…", "Configure provider…").
  5. **Configure media provider (D20, D26, D32, D35, D36) and cost reminders / legacy `.ts` list**: render password fields/configuration items from `ProviderDescriptor` fields with the explanation "The app will use this key to connect to X."; saving calls `apply_media_provider_settings(Configure)`, and on success shows D21/D31 "Provider settings saved". The cost reminder dialog reads and writes `CostReminder` (enable toggle + reminder value ≥ 0, defaults true / 30). The legacy `.ts` provider read-only list shows file name, provider ID, SHA-256 and configuration keys; the delete dialog enables "Delete" only after the user types the complete file name exactly (calling `MediaProviderChange::RemoveLegacy`).
- **Cautions and pitfalls**
  - Forms must never echo the stored API key in plain text (`TextProviderEntry` / `MediaProviderEntry` only provide `has_api_key()`); pass `api_key: None` when the password field is unchanged, and pass `Some(String::new())` when the user explicitly clicks "Clear key".
  - Every modification passes the latest `expected: SettingsRevision` by value, and on `app.conflict` re-reads and asks the user to confirm before retrying.
- **Logging**　Log `logging::debug!(action = "settings.text_provider.save" | "settings.media_provider.save" | "settings.discover_models" | "settings.media_balance")`; never log API keys, request header values or Base URLs.
- **i18n**　Fill in `crates/ui/locales/settings_models.yml`:

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `models.count` | %{count} models | %{count} 个模型 | {0} 个模型 |
| `models.text.add_provider` | Add provider… | 添加供应商… | 添加供应商 |
| `models.text.edit_provider` | Edit provider… | 编辑供应商… | 编辑供应商 |
| `models.text.edit_model` | Edit model… | 编辑模型… | 编辑模型 |
| `models.text.fetch_models` | Fetch models | 获取模型列表 | 获取模型列表 |
| `models.text.retry_fetch` | Retry fetch | 重试获取 | — |
| `models.text.found_models` | Found %{count} available models | 找到 %{count} 个可用模型 | — |
| `models.text.saved` | Model settings saved | 已保存模型设置 | — |
| `models.text.err_id_exists` | Provider ID already exists. | Provider ID 已存在。 | Provider ID 已存在 |
| `models.text.err_model_dup` | Model ID cannot be empty or duplicated. | 模型 ID 不能为空或重复。 | 模型 ID 不能为空或重复 |
| `models.text.err_tokens` | Token limits must be positive integers or empty. | token 限制必须为正整数或留空。 | token 限制必须为正整数或留空 |
| `models.media.configure` | Configure provider… | 配置供应商… | — |
| `models.media.saved` | Provider settings saved | 已保存供应商设置 | — |
| `models.media.status_ready` | Ready | 可用 | — |
| `models.media.status_unconfigured` | Setup needed | 待配置 | — |
| `models.media.balance` | Balance | 余额 | 余额 |
| `models.media.cost_reminder` | Cost reminder… | 费用提醒… | 费用提醒 |
| `models.media.legacy_title` | Legacy .ts providers | 旧版 .ts 供应商 | — |
| `models.media.legacy_delete_hint` | Type "%{file}" to confirm deletion. | 输入“%{file}”以确认删除。 | — |
| `models.delete_provider.title` | Delete provider "%{name}" and its models? | 确定删除供应商“%{name}”及其全部模型？ | 确定删除此供应商及其模型？ |

- **Tests**　`crates/ui/tests/settings_models.rs`: cover rejection of invalid URLs/duplicate IDs/duplicate request headers, model discovery success (checking and adding) / failure (`providers.unauthorized` D10) / cancel, editing model reasoning tier validation, media providers filtered by type with status changing from setup needed to ready after configuration, balance refresh caching and `fresh`, legacy `.ts` deletion disabled on a file name mismatch and enabled after a match, and `app.conflict` revision conflict handling.
- **Completion conditions**　`cargo test -p ui --test settings_models --locked` is fully green; spot-check the key light and dark prototype frames D1–D3 and D10–D37 one by one.

---

### UI-20 Connector settings (D5, D9) and authorization approval cards

- **Purpose**　Implement the settings "Connectors" section (D5 MCP server table, connection details, A2A team connect/disconnect; D9 adding an MCP server with quick creation, JSON import, `.dxt`/`.mcpb` import and test connection) plus explicit authorization dialogs for the 5 types of connector `ApprovalRequest`.
- **Prerequisites**　Wave 3c; MCP test/MCPB/A2A runtime operations merge with [`issues/app-connectors-integration.md`](../../../issues/app-connectors-integration.md), and the already implemented `connector_settings()` / `apply_connector_command` / `ImportMcpServers` / approvals go through the real implementation before merging; the page only reads `ConnectorSettingsSnapshot::view()` and modifies through typed `ConnectorSettingsCommand`, never assembling private JSON, and other operations show a clear unavailable explanation on `app.connector_operation_unavailable`. Read `master:apps/web/src/components/settings/panels/pluginMarket/mcpServers.vue`, `master:apps/web/src/components/settings/panels/pluginMarket/mcpImportForm.vue` and `docs/migration/modules/connectors.md`. Compare against prototype frames: D5 `39:18626`/`39:23959`, D9 `39:19864`/`39:24446`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/settings/connectors.rs` | Modify | `ConnectorsPage` (D5), `AddMcpServerDialog` (D9 quick/JSON/MCPB three modes), `ConnectorDetailSheet`, `A2aTeamDialog`, `render_connector_approval_dialog` |
| `crates/ui/locales/settings_connectors.yml` | Modify | D5/D9 MCP, A2A and the five connector authorization approval prompt entries |
| `crates/ui/tests/settings_connectors.rs` | Create | MCP add/edit/delete and revision conflicts, D9 form validation, delete second confirmation, the 5 connector `ApprovalRequest` types showing a summary and emphasizing that external executable changes are not covered, `app.connector_operation_unavailable` degradation hint |

- **Interface**

```rust
pub struct ConnectorsPage { }

pub fn open_connector_approval_dialog(
    approval: app::PendingApproval,
    app_state: gpui_kit::Entity<crate::state::AppState>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
);
```

- **Steps**
  1. The upper part of the D5 page is the MCP server `DataTable` (name, type stdio / Streamable HTTP / SSE, status running / stopped / connection failed, enable/disable toggle, view connection details…, delete second confirmation) + an "Add connector…" button; the lower part is the A2A team list (name, address, online tag, "Disconnect") + "Connect team…".
  2. The D9 add MCP server dialog supports three tabs: quick creation (name ≤ 100, transport, command with one argument per line or an HTTP(S) URL, working directory, environment variable/request header key-value pairs, "Test connection" calling `start_connector_operation`, and the hint "Takes effect on the next Agent turn after saving"), import from JSON (≤ 1 MB), import DXT/MCPB bundles (≤ 50 MB).
  3. The connection detail sheet shows the list of discovered tools, recent errors and the current `connector_grants` authorization summary.
  4. `open_connector_approval_dialog` handles `ApprovalRequest::{ProcessLaunch, NonLoopbackHttp, BundleInstall, BundleRemoval, RuntimeProbe}`, showing the `ApprovalDigest` summary and explicitly stating "Approval covers this configuration digest only and does not cover later changes to external executables."; submit `answer_approval` per the approved scope.
- **Cautions and pitfalls**
  - Do not implement "Openflow as an MCP server" or an inbound A2A settings panel.
  - Deleting an MCP server must go through an `AlertDialog` naming the server, and cancel must not call `apply_connector_command`.
- **Logging**　Log `logging::debug!(action = "connectors.save" | "connectors.test" | "connectors.approval")`, without request headers, environment variables, URLs or access tokens.
- **i18n**　Fill in `crates/ui/locales/settings_connectors.yml`:

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `connectors.mcp.title` | MCP servers | MCP 服务器 | MCP连接器 |
| `connectors.mcp.add` | Add connector… | 添加连接器… | — |
| `connectors.mcp.detail` | View details… | 查看连接详情… | — |
| `connectors.mcp.test` | Test connection | 测试连接 | 测试连接 |
| `connectors.mcp.next_turn_hint` | Takes effect on the next Agent turn. | 保存后在下一轮 Agent 对话生效。 | 保存后在下一轮 Agent 对话生效 |
| `connectors.mcp.delete_title` | Delete MCP server "%{name}"? | 确定删除“%{name}”？ | 确定删除"X"吗？ |
| `connectors.a2a.title` | A2A teams | A2A 团队 | — |
| `connectors.a2a.connect` | Connect team… | 连接团队… | — |
| `connectors.a2a.disconnect` | Disconnect | 断开连接 | — |
| `connectors.approval.binary_caveat` | Approval covers this configuration digest only and does not cover later changes to external executables. | 此授权仅覆盖当前配置摘要，不覆盖外部可执行文件后续内容变化。 | — |

- **Tests**　`crates/ui/tests/settings_connectors.rs`: cover adding/editing/deleting MCP servers, revision conflict hints, delete cancellation not calling `app`, the five connector approval types being displayed with decisions returned, and unwired operations returning `app.connector_operation_unavailable` with a readable hint.
- **Completion conditions**　`cargo test -p ui --test settings_connectors --locked` is fully green; check light and dark visuals against D5 `39:18626`/`39:23959` and D9 `39:19864`/`39:24446`.

---

### UI-21 Logs and diagnostics settings (D6–D8)

- **Purpose**　Implement the settings "Logs & diagnostics" section (D6 time range/level/search filters with a virtualized `DataTable` and structured field row expansion; D7 diagnostics bundle export dialog and cancellation; D8 export completion dialog with "Show in Finder"), and ensure all SQLite queries run on background threads and never block the UI thread.
- **Prerequisites**　Wave 3c; read `crates/logging/src/handle.rs` and `docs/migration/modules/logging.md`. Compare against prototype frames: D6 `39:19021`/`39:24055`, D7 `39:19286`/`39:24174`, D8 `39:19732`/`39:24316`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/settings/logs.rs` | Modify | `LogsDiagnosticsPage` (D6), `ExportDiagnosticsDialog` (D7), `ExportCompleteDialog` (D8) |
| `crates/ui/locales/settings_logs.yml` | Modify | D6–D8 time ranges, levels, table headers, export explanation and logging unavailable empty state entries |
| `crates/ui/tests/settings_logs.rs` | Create | Background paged queries and filter debouncing, structured field row expansion, exporting the diagnostics bundle and cancelling midway, D8 show in Finder, `app.logging_unavailable` empty state |

- **Interface**

```rust
pub struct LogsDiagnosticsPage { }
```

- **Steps**
  1. Check `app_state.handle().logs().handle()`: when it is `None` (`app.logging_unavailable`), show the empty state and degradation reason; when present, call `LogHandle::query(LogQuery)` on a background thread for paged reads and subscribe to `LogHandle::subscribe()` for live deltas (coalesced per frame).
  2. D6 filter bar: time range (last 15 minutes / 30 minutes / 1 hour / 24 hours / 7 days), level (All / Error / Warning / Info / Debug), search box (200 ms debounce), "Export diagnostics bundle…". The virtualized `DataTable` columns: time (tabular numbers), level (semantic `Tag`), source (target), event message; clicking a row expands the structured field table through `motion.rs` `MotionReveal`.
  3. D7 export dialog: export scope (by time range / all), time range selection, the explanation "The bundle will be saved in the exports folder inside the Openflow log directory.", "Cancel" and "Export". Export calls `LogHandle::export_diagnostics(range, &|| cancel_flag.load(Ordering::Relaxed))` through `cx.background_spawn`, registering task progress and allowing cancellation at any time.
  4. D8 completion dialog: show the exported file name (such as `openflow-diagnostics-*.zip`), "Done" and "Show in Finder" (`FileManager::reveal`).
- **Cautions and pitfalls**
  - `LogHandle::query` and `LogHandle::export_diagnostics` are synchronous SQLite/IO calls and must never be called on the GPUI foreground thread.
  - Increment the request sequence number when searching or switching the time range, discarding late results from older queries.
- **Logging**　Log export start and completion with `logging::debug!(action = "logs.export", cancelled)`, without the exported file's full path or the search term.
- **i18n**　Fill in `crates/ui/locales/settings_logs.yml`:

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `logs.range.15m` | Last 15 minutes | 最近 15 分钟 | — |
| `logs.range.30m` | Last 30 minutes | 最近 30 分钟 | — |
| `logs.range.1h` | Last 1 hour | 最近 1 小时 | — |
| `logs.range.24h` | Last 24 hours | 最近 24 小时 | — |
| `logs.range.7d` | Last 7 days | 最近 7 天 | — |
| `logs.level.all` | All levels | 全部级别 | — |
| `logs.search.placeholder` | Search logs | 搜索日志 | — |
| `logs.export.button` | Export diagnostics… | 导出诊断包… | — |
| `logs.export.title` | Export diagnostics | 导出诊断包 | — |
| `logs.export.hint` | The bundle will be saved in the exports folder inside the Openflow log directory. | 诊断包将保存在 Openflow 日志目录的 exports 文件夹。 | — |
| `logs.export.done_title` | Diagnostics exported | 诊断包已导出 | — |
| `logs.export.done` | Done | 完成 | — |
| `logs.unavailable.title` | Logging is unavailable | 日志暂不可用 | — |

- **Tests**　`crates/ui/tests/settings_logs.rs`: write real temporary log records and verify time/level/keyword filtering, row field expansion, export producing a zip and then opening D8 with "Show in Finder" triggering `RecordingPlatformPorts`, cancelling the export not showing D8, and the `app.logging_unavailable` empty state.
- **Completion conditions**　`cargo test -p ui --test settings_logs --locked` is fully green; check visuals against the 6 D6/D7/D8 light and dark prototype frames.

---

### UI-15b Full AI assistant view (cards, composer, history and automations)

- **Purpose**　On top of `UI-15a`'s high-performance million-character `TranscriptModel`, build the complete "AI assistant" panel on the right of the workspace: header with sub-agent / node tool controls, goal bar / automation status bar / queue panel / plan review card, all message cards, the full-featured composer (`@` three-source mentions, `/` commands and skills, attachments and long-paste-to-file, Enter queue / ⌘Enter steer, model and reasoning popover, context usage ring), history conversations and the automation three-view sheet.
- **Prerequisites**　`UI-15a` and [app U2](app.md#u2-synchronous-pending-reads-and-progress-event-coalescing), [U3](app.md#u3-session-management-skills-automation-and-mention-candidates), [U4](app.md#u4-providers-model-settings-and-balance-queries), [U11](app.md#u11-personalization-documents-local-memory-and-node-tool-permissions). Read `master:apps/web/src/components/agent/**`, `master:apps/web/src/components/modelPopover.vue` and `master:packages/nodes/trumanMap/src/agentConversation/agentQuestionCard.vue`. Compare against prototype frames: B1 `34:14284`/`39:20219`, B3 `41:29511`/`41:30359`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/agent/panel.rs` | Modify | `AgentPanel` shell, header (double-click/Enter inline rename 1–80 characters, long thinking tag, sub-agent popover and back to parent Agent, node tool control dialog `agentNodeTools`, ⋯ menu), goal bar, automation status bar, queue panel, plan review card |
| `crates/ui/src/agent/cards.rs` | Modify | All transcript row rendering: empty-state welcome card, user bubbles and actions, assistant Markdown blocks, thinking card (shimmer on the last 3 lines + collapse/expand), tool card (dedicated card + browser turn panel + ≤ 16 KB JSON / > 16 KB plain text), command card + full-output virtual list sheet, patch approval card (`DiffState` collapsed by default for > 3 files or > 500 lines), multi-field question card, plan checklist, sub-agent card |
| `crates/ui/src/agent/composer.rs` | Modify | Standalone `Composer` entity (not notified during streaming): top drag handle to adjust height (44 px to half screen, ↑/↓ 16 px), `@` three-source mention menu (`mention_candidates` / `resolve_mention`, 180 ms debounce, multi-output multi-select, at most 20), `/` command and skill menu (normalizing `／`/`、`), attachments and pasting > 2000 characters / 30 lines converting to `粘贴文本.txt` (pasted text, restorable), Enter queue / ⌘Enter steer, model and reasoning popover, context usage ring indicator (75% warning / 90% danger) |
| `crates/ui/src/agent/history_and_auto.rs` | Modify | History conversation sheet (grouped by day, read-only legacy sessions, rename/branch/delete with last-session protection `app.last_session`) and the automation three-view sheet (list / create-edit / run records with result navigation highlighting) |
| `crates/ui/locales/agent.yml` | Modify | The full set of AI assistant entries (header, goal, automation, queue, plan review, approval/question/tool/thinking cards, mentions/skills/attachments, history conversations, node tool controls) |
| `crates/ui/tests/agent_panel.rs` | Create | Complete streaming and stopping, queueing (Enter) and steering (⌘Enter) with edit withdrawal, Enter not sending during IME composition (`TestInput`), `/` commands and `@` three-source multi-output mentions, pasting > 2000 characters converting to an attachment and restoring, the three replies and expired state of command and patch approvals with a prominent unsandboxed warning, multi-field question form and skipping, the plan review three buttons, read-only legacy sessions, deleting the last session disabled with `app.last_session`, automation add/edit/delete and delete confirmation |

- **Interface**

```rust
pub struct AgentPanel { }
impl AgentPanel {
    pub fn new(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        prefs: gpui_kit::Entity<crate::state::UiPreferences>,
        counters: std::sync::Arc<crate::perf::WorkloadCounters>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self;
    pub fn open_history_sheet(&mut self, window: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<Self>);
    pub fn insert_skill_command(&mut self, skill_name: &str, window: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<Self>);
    pub fn jump_to_approval(&mut self, approval_id: &app::ApprovalId, cx: &mut gpui_kit::Context<Self>);
}
```

- **Steps**
  1. `AgentPanel` maintains a cache of multiple active session views within the project (keeping streaming subscriptions alive when switching away, stopping and cleaning up automatically on project switch), following a vertical stack layout: header → `MessageScroller` (`flex_1().min_h_0()`) → compaction status bar → goal bar → automation status bar → queue panel → plan review card (replacing the composer while waiting for `exit_plan_mode`) → standalone `Composer` entity.
  2. The header implements double-click/Enter inline rename (1–80 characters, IME safe; the first message of a new session automatically takes the first 80 characters as its name), the sub-agent popover (entering a child session shows "Back to parent Agent"), the node tool control dialog (reading and writing `agentNodeTools`: 3 toggles + up to 100 additional tool names per category validated by `^[a-z][a-zA-Z0-9]{0,63}$` with automatic `node:` stripping) and the ⋯ menu (new conversation, branch, compact, history, automations, show in Finder).
  3. Card rendering (`cards.rs`):
     - Thinking card: expands automatically while streaming with a 1-decimal-second timer + `ShimmerText` on the last 3 lines (stopping immediately to static secondary text when thinking ends or `cx.reduce_motion()`), collapsing automatically when done; clicking to expand is driven through `Transition` (180 ms `Easing::EaseOut`) into `MotionReveal::new` and builds virtualized chunks on demand; before the first token arrives it shows a `Keyframes` three-dot pulse (destroyed immediately when the first token arrives or on cancel);
     - Tool call card: canvas tools render clickable node chips for navigation; browser tools in one turn merge into a single browser panel; raw parameters/results expand through `MotionReveal`, with ≤ 16 KB highlighted JSON (20 lines / 4 KB by default) and a > 16 KB plain-text scrolling view with copy;
     - Command card: when unsandboxed, marked prominently with an `Alert`/warning color, keeping the last 200 lines in the card, with "View all output" opening a `Sheet` virtual list through `Presence` + `Elevation::Popover`;
     - Patch approval card: rendered with `DiffState`, calling `set_file_collapsed` by default for > 3 files or > 500 lines and setting `with_syntax_max_line_length`; only "Deny", "Abort" and "Approve" are offered (no "agree to all"), and expired ones turn gray and are labeled "Expired";
     - Question card: supports multi-field forms (radio / checkbox / select / number / switch / textarea / input, ≤ 8000 characters) with required validation and "Skip";
     - The B3 results-needing-check tool card shows "The request may have been submitted. Check the provider's task status first." with "Check task status" (`resume_generation`).
  4. Standalone `Composer` entity:
     - The composer is fully decoupled from `TranscriptModel`, uses `AppTheme::shadow(Elevation::Control)` (Tactile already includes the inner highlight), and `WorkloadCounters::composer_notifies == 0` during streaming;
     - The `@` menu calls `mention_candidates` (current canvas / other canvases / global assets), with a 180 ms debounced search, a virtualized list (`Presence` + `Elevation::Popover`), a "Load more" paging button, multi-output node multi-select and "Insert mention" then `resolve_mention` to insert chips (at most 20; clicking a chip previews text truncated to 12000 characters);
     - The `/` menu automatically normalizes full-width `／` and `、`: built-in `/plan`, `/goal`, `/compact`, `/automations`, `/timer` and `/skill:<name>`;
     - Attachments ≤ 100 MB, text ≤ 400 KB, at most 20; pasting > 2000 characters or > 30 lines automatically converts to `粘贴文本.txt` (pasted text, ≤ 100000 characters) and can be restored;
     - While running, Enter sends plain text as a queue (`DeliveryMode::FollowUp`) and ⌘Enter steers (`DeliveryMode::Steer`), with attachments/mentions forbidden and a hint shown; when idle, ↑ edits the previous message; during IME composition, Enter/Esc/arrow keys are intercepted and handed to the IME;
     - The bottom bar's model and reasoning popover uses the GPUI Kit `List` (`ListState::searchable(true)`, grouped by provider and searchable, resetting invalid tiers when switching models), the context usage ring (75% warning, 90% danger, details on hover) and the responsive voice input microphone button reading `AppState::is_asr_ready()` (hidden automatically when ASR is not ready, without wave 5 modifying this file).
  5. History conversation and automation sheets: both enter and exit through `Presence` + `Elevation::Popover`; history is grouped by today/yesterday/earlier, legacy `master` sessions are labeled "Readonly" and open showing `agent.session_invalid`, and deletion calls `delete_agent_session` (hidden/disabled when only 1 session remains, with `app.last_session` as the fallback); automation covers three views (list, edit with frequency, time zone, run location, model and all validations, run records), and navigating from a result or approval to the target message triggers a single 600 ms `Keyframes` highlight flash (a static emphasis border under `reduced_motion`).
- **Cautions and pitfalls**
  - Approval and question cards always rely on `pending_approval(id)` / `pending_question(id)` and must not assume from local cache that a request is still valid; a late submission receiving `agent.approval_invalid` switches immediately to the expired state.
  - Deleting a message and editing/resending are forbidden while running; editing and resending must wait for server confirmation before truncating and replacing the local subsequent transcript.
- **Logging**　Log `logging::debug!(action = "agent.send" | "agent.steer" | "agent.stop" | "agent.approval" | "agent.delete_session")` (with `session_id` / `task_id` spans); never log prompts, replies, attachment names, commands or patch content.
- **i18n**　Fill in `crates/ui/locales/agent.yml` (key keys follow; cover all the regions above in full):

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `agent.title` | AI assistant | AI 助手 | AI 对话 |
| `agent.long_thinking` | Long thinking | 长思考 | — |
| `agent.new_chat` | New chat | 新对话 | 新对话 |
| `agent.branch` | Branch conversation | 分支当前会话 | 从此消息创建分支 |
| `agent.compact` | Compact context | 压缩上下文 | 压缩上下文 |
| `agent.history` | Conversation history | 历史对话 | 历史对话 |
| `agent.automations` | Automations | 自动化 | 自动化任务 |
| `agent.node_tools` | Node tool permissions… | 节点工具控制… | 节点工具控制 |
| `agent.subagent.back` | Back to parent Agent | 返回父 Agent | 返回父 Agent |
| `agent.thinking.active` | Thinking · %{seconds}s | 思考中 · %{seconds} 秒 | {0} 秒 |
| `agent.thinking.done` | Thought for %{seconds}s | 已思考 %{seconds} 秒 | — |
| `agent.thinking.expand` | Expand | 展开 | — |
| `agent.approval.patch_title` | Approval needed · Modify %{count} files | 需要批准 · 修改 %{count} 个文件 | — |
| `agent.approval.unsandboxed` | Runs without sandbox | 不带沙箱运行 | — |
| `agent.approval.approve` | Approve | 批准 | 批准执行 |
| `agent.approval.deny` | Deny | 拒绝 | — |
| `agent.approval.abort` | Abort | 中止 | — |
| `agent.approval.expired` | Expired | 已失效 | — |
| `agent.plan_review.title` | Plan review | 计划评审 | 计划评审 |
| `agent.plan_review.discuss` | Discuss | 讨论 | 讨论 |
| `agent.plan_review.revise` | Keep planning | 继续规划 | 继续规划 |
| `agent.plan_review.approve` | Approve & run | 批准执行 | 批准执行 |
| `agent.composer.placeholder` | Continue… @ to mention nodes or files, / for skills | 继续说… @ 引用节点或文件，/ 调用技能 | 输入消息，@ 提及… |
| `agent.composer.send` | Send | 发送 | 发送消息 |
| `agent.composer.queue` | Queue | 排队发送 | 排队发送 |
| `agent.composer.steer` | Steer | 引导 | 引导 |
| `agent.composer.stop` | Stop | 停止 | 停止生成 |
| `agent.composer.jump_latest` | Jump to latest | 回到最新消息 | 回到最新消息 |
| `agent.context.label` | Context %{percent}% · %{used}/%{limit} | 上下文 %{percent}% · %{used}/%{limit} | 上下文用量 |
| `agent.mention.current_canvas` | Current canvas | 当前画布 | 当前画布 |
| `agent.mention.other_canvases` | Other canvases | 其他画布 | 其他画布 |
| `agent.mention.global_assets` | Global assets | 全局素材 | 全局素材 |
| `agent.mention.insert` | Insert mention | 插入引用 | 插入引用 |
| `agent.history.readonly` | Readonly | 只读 | — |
| `agent.history.delete_title` | Delete conversation "%{name}"? | 删除对话“%{name}”？ | 移除历史对话 |
| `agent.question.submit` | Submit answer | 提交回答 | 提交回答 |
| `agent.question.skip` | Skip | 跳过 | 跳过 |

- **Tests**　`crates/ui/tests/agent_panel.rs`: use `TestWindowExt` + `TestInput` + `ScriptedTextProvider` to verify `WorkloadCounters::composer_notifies == 0` when typing during streaming output, pressing `enter` during IME `compose_text` not triggering a send while sending after `commit_text`, Enter queueing and ⌘Enter steering while running, queue editing and deletion, `/` commands and `@` three-source multi-output selection, pasting > 2000 characters automatically converting to `粘贴文本.txt` (pasted text) and being restorable, command approval with the unsandboxed warning and the three replies, a large patch (4 files, 600 lines) collapsed by default, `agent.approval_invalid` switching to the expired state, multi-field question required validation and skipping, opening a read-only legacy session showing `agent.session_invalid`, deletion disabled when only 1 session remains, and automation create/edit/delete confirmation (cancel not calling `update_automation`).
- **Completion conditions**　`cargo test -p ui --test agent_panel --locked` is fully green; check visuals against the B1 `34:14284`/`39:20219` and B3 `41:29511`/`41:30359` light and dark prototype frames.

---

### UI-F Frame compositing shared by video and offscreen preview

- **Purpose**　Let C6 and the three offscreen preview tools display the latest frame through the same cross-platform GPUI path, ensuring the atlas can be reclaimed after frame changes and on close.
- **Prerequisites**　`UI-1` has declared the `live_frame` module and locked GPUI Kit. Read the [frame compositing specification](../modules/ui.md#frame-composition-for-video-and-offscreen-previews) and the locked version's `RenderImage::new`, `Window::{on_next_frame, drop_image, has_image_atlas_entry}`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/live_frame.rs` | Modify | Only responsible for frame boundary validation, conversion, window compositing and release |

- **Interface**

```rust
pub(crate) struct LiveFrameSurface { }

impl LiveFrameSurface {
    pub(crate) fn new(window: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<Self>) -> Self;
    pub(crate) fn reset(&mut self, keep_current: bool, window: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<Self>) -> u64;
    pub(crate) fn submit(&mut self, generation: u64, sequence: u64, width: u32, height: u32, rgba8: std::sync::Arc<[u8]>, window: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<Self>) -> bool;
}
```

- **Steps**
  1. `reset` withdraws pending frames of the current generation and returns the new generation; only a same-source seek or camera refresh may keep the current image. Changing the source, hiding or closing always releases. Make `submit` return `false` for invalid dimensions, byte counts, generations or non-increasing sequence numbers, and replace the single pending slot for all other frames.
  2. Allow only one background conversion or one pending delivery result. Receive results with a weak entity and re-validate the generation. After the new image is ready, merge the window update with `Window::on_next_frame`, notify the view and evict the old atlas entry only after a successful replacement. Do not wake the window when there is no submission or completion callback.
  3. `render` only reads the current `Arc<RenderImage>` and presents it with `img` at the original aspect ratio. Remove the last image using the held release subscription and the caller's hide/close events. When the window is already closed, its atlas is released by window destruction; background tasks must not extend the window's lifetime.
- **Cautions and pitfalls**　`RenderImage` uploads as BGRA; use the existing `image::Frame` and `RenderImage::new([frame])` without adding dependencies. Do not fake texture updates with a repeated ImageId, and do not release only the CPU reference.
- **Logging**　Log rejected invalid dimensions once at `warn` (width, height, error category), log eviction failures at `warn`, and frame counts at `trace`. No pixel or path logging.
- **i18n**　No user copy; C6 and scene callers show their own error states.
- **Tests**　In the `tests` module of `live_frame.rs`, check channels with red and blue pixel fixtures; in a GPUI test window, render, change frames, hide and reopen in sequence, first asserting with `has_image_atlas_entry` that the first frame was uploaded, then verifying that the old image after a frame change and the last frame after closing have been evicted. Use a slow consumer, an old generation, oversized dimensions and pausing to verify the capacity cap and no extra frames.
- **Completion conditions**　`cargo test -p ui --lib --locked live_frame::tests` is fully green. Continuous playback/dragging and resource peaks on a real GPU are accepted per [real window performance](../../../issues/ui-real-window-performance.md).

---

### UI-22 Video/audio playback (C6) and media built-in nodes (video / audio / frame analysis)

- **Purpose**　After the `media` module and its `app` assembly are delivered, wire real audio/video frame playback, the C6 video viewer and the video, audio and frame analysis built-in node views and processing tools.
- **Prerequisites**　Waves 4b, `UI-F` and [app U14](app.md#u14-player-and-media-tool-assembly) have merged. Read `master:apps/web/src/components/videoPlayer.vue` and `master:packages/nodes/{videoNode,audioNode,frameAnalysisNode}/src/index.vue`. Compare against prototype frames: C6 `39:17532`/`39:23062`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/home/asset_viewer.rs` | Modify | Replace the degraded shell of `open_video_viewer` with real `media` frame playback, play/pause, progress dragging, ±5 s, volume, speed, fullscreen and compatible preview hints |
| `crates/ui/src/canvas/nodes/media_nodes.rs` | Modify | `VideoNodeView` (hover playback, capture current/first/last frame, clip retake, extract audio, split audio/video, trim/color/subtitle tools), `AudioNodeView` (waveform player, speech to text, trim, speed), `FrameAnalysisNodeView` (key frames/clips/audio checkboxes, AI assistance ≤ 2000 characters, 12-item grouped export `S01`/`M01`/`A01`) |
| `crates/ui/locales/media.yml` | Modify | C6 player, video/audio/frame analysis node tools and compatible preview transcode entries |
| `crates/ui/tests/media_nodes.rs` | Create | C6 space/←→/↑↓/Escape controls, video node frame capture and tools generating child nodes, audio waveform and speech-to-text entries, frame analysis cancellation and grouped output, FFmpeg missing hint entry |

- **Interface**

```rust
pub struct VideoPlayerView { }
pub struct AudioWaveformPlayer { }
```

- **Steps**
  1. In `asset_viewer.rs` implement `VideoPlayerView` (C6): obtain the session through `AppHandle::open_media_player`, subscribe to state and hand the latest frame to `LiveFrameSurface` through `app::media_view::VideoFrame::shared_rgba`. When seeking, reject old snapshots according to the minimum playback generation returned by `MediaPlayback::seek` and reset the compositing generation. Stop subscriptions and decoding on close, source change and canvas hover exit. Provide play/pause (space), monospaced time "00:00 / 00:08", a progress slider, ←/→ ±5 seconds, ↑/↓ volume and mute, speed, fullscreen, screenshot and a "Preparing compatible preview…" status bar.
  2. In `media_nodes.rs` replace `UI-12`'s degraded cards with `VideoNodeView`, `AudioNodeView` and `FrameAnalysisNodeView`, implementing the complete parameter panels, tool dialogs (presets, fine-tuning parameters, input source selection, "Apply to new node") and the processing mask "Cancel processing".
  3. Waveforms go through `AppHandle::media_waveform`; local tools and frame analysis go through `AppHandle::start_media_operation`, reading progress and cancellation from the `TaskHandle`, refreshing the original project and canvas on success. Speech transcription, AI assistance and clip retake go through the corresponding assembly of the U14 public contract, with entries controlled by capability state. Show the reason when a feature is unavailable. Frame analysis passes the media type checkboxes in the same request; after the response, show the report and committed groups.
  4. When `media.ffmpeg_missing` occurs, provide a recovery path. If `UI-24` is already wired, navigate to FFmpeg settings after confirmation; otherwise keep the missing hint and accept local playback and processing with the system FFmpeg already detected in settings.
- **Cautions and pitfalls**
  - During playback refresh on the latest frame notification; when paused, accept only the single frame produced by a seek. Pause or close the session and release dynamic images when hidden, when switching away from the tab or when hover ends. Asset preview and node players reuse the same compositing implementation.
- **Logging**　Log `logging::debug!(action = "media.play" | "media.extract_frame" | "media.frame_analysis")`, without media file paths.
- **i18n**　Fill in `crates/ui/locales/media.yml`. Add `error.<code>` and `task.stage.<code>` keys for [media events and errors](../modules/media.md#events-and-errors) and the corresponding U14 capabilities, and test that the key sets and parameters of both languages match.

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `media.player.play` | Play | 播放 | — |
| `media.player.pause` | Pause | 暂停 | — |
| `media.player.speed` | Playback speed | 播放速度 | 播放速度 |
| `media.player.fullscreen` | Fullscreen | 全屏 | 全屏 |
| `media.player.transcoding` | Preparing compatible preview… | 正在生成兼容预览… | 正在生成兼容预览… |
| `media.ffmpeg.required_title` | FFmpeg required | 需要 FFmpeg | — |
| `media.ffmpeg.required_body` | This audio or video action requires FFmpeg. Download and install it now? | 这项音视频处理需要 FFmpeg，现在下载并安装吗？ | 这项音视频处理需要 FFmpeg…现在下载并安装吗？ |
| `media.ffmpeg.missing_body` | This audio or video action requires an available FFmpeg installation. | 此操作需要可用的 FFmpeg。 | — |
| `media.video.capture_frame` | Capture frame | 截取视频帧 | — |
| `media.audio.transcribe` | Transcribe to text | 语音转文字 | — |
| `media.frame_analysis.start` | Start analysis | 开始分析 | — |
| `media.tool.apply_new_node` | Apply to new node | 应用到新节点 | 应用到新节点 |

- **Tests**　`crates/ui/tests/media_nodes.rs`: use fake frame streams to verify C6 keyboard controls (space, ←/→, ↑/↓, Escape releasing the playback handle), video node cancellation, frame analysis checked export, and `media.ffmpeg_missing` giving the corresponding recovery action with or without a settings entry.
- **Completion conditions**　`cargo test -p ui --test media_nodes --locked` is fully green; play, seek and cancel in a real window through the system FFmpeg and check C6 `39:17532`/`39:23062`. After speech transcription, AI assistance and retake are wired, verify each item; report fake port results separately.

---

### UI-23 Plugins page and declarative `UiTree` rendering

- **Purpose**　After the `plugins` module and its `app` assembly are delivered, implement the local "Plugins" management page shared by the home page and settings, and the `plugin_ui` renderer that safely renders a plugin's declarative `UiTree` as GPUI Kit components.
- **Prerequisites**　Wave 4b; the [plugins module specification](../modules/plugins.md) and its `app` assembly have passed acceptance. Read `master:apps/web/src/components/settings/panels/pluginMarket/index.vue`, `master:apps/web/src/components/settings/panels/pluginMarket/pluginConfigDialog.vue` and `master:apps/web/src/components/settings/panels/pluginMarket/skillEditorDialog.vue`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/plugin_ui.rs` | Modify | `render_ui_tree` (strict validation of node count/depth caps and the fixed component allowlist, using only `AppTheme` tokens, with `UiEvent` callbacks) |
| `crates/ui/src/home/plugins.rs` | Modify | `PluginsView` (search, installing a local plugin bundle ≤ 20 MB, type filters with counts: all/node/file extension/skill/tool, hide built-in, enable/disable, configuration forms, export/share, skill/README viewing, uninstall second confirmation) |
| `crates/ui/locales/plugins.yml` | Modify | Plugins page, installation risk warning, unsupported format, uninstall confirmation and invalid `UiTree` degradation entries |
| `crates/ui/tests/plugins_ui.rs` | Create | Fixed component allowlist rendering and `UiEvent` callbacks, rejection of over-depth/over-node-count/invalid component trees, installation confirmation and cancel, uninstall confirmation and cancel, plugin copy falling back to English when missing |

- **Interface**

```rust
pub const MAX_UI_TREE_NODES: usize = 512;
pub const MAX_UI_TREE_DEPTH: usize = 16;

pub fn validate_and_render_ui_tree(
    tree: &app::UiTree,
    on_event: impl Fn(app::UiEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> Result<gpui_kit::AnyElement, crate::plugin_ui::UiTreeValidationError>;
```

- **Steps**
  1. `plugin_ui.rs` implements allowlist validation (total node count ≤ 512, depth ≤ 16, only the declarative components and semantic style enums defined in `plugins.md`, arbitrary styles or scripts forbidden) and maps them to the corresponding GPUI Kit controls; interaction events construct `UiEvent` and are handed to `app` through the callback; plugin copy is taken from the plugin bundle's `i18n/*.json` by current language, falling back to English.
  2. `home/plugins.rs` implements the local plugin management page (no online marketplace or cloud installation entry appears anywhere): search, installation file selection (≤ 20 MB, showing the risk warning "Plugins may execute code and access local files…" and asking for confirmation before installation), type filter chips with counts, a "Hide built-in plugins" checkbox, plugin cards (enable/disable toggle, configuration dialog with red dots on unfilled required fields, export/share, clicking opens the skill file tree/Markdown editor or README, uninstall via `AlertDialog` "Uninstall \"X\" and its files?").
  3. Also wire the settings "Plugins" "Installed" tab and the canvas plugin node view.
- **Cautions and pitfalls**
  - Invalid `UiTree`s must never panic or block canvas rendering; always fall back to a safe degradation card and log one `warn`.
  - Before closing the skill file editor with unsaved changes, prompt with "Discard changes / Keep editing" confirmation.
- **Logging**　Log invalid trees with `logging::warn!(reason = ?err, "plugin ui tree rejected")`; log installs and uninstalls with `logging::info!(action = "plugins.install" | "plugins.uninstall")`, without plugin local paths.
- **i18n**　Fill in `crates/ui/locales/plugins.yml`:

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `plugins.title` | Plugins | 插件 | 插件 |
| `plugins.install` | Install plugin… | 安装插件… | 安装插件 |
| `plugins.hide_builtin` | Hide built-in plugins | 隐藏内置插件 | 隐藏内置插件 |
| `plugins.install_warning` | Plugins may execute code and access local files. Install only from sources you trust. | 插件可能执行代码并访问本地文件，请仅安装来自可信来源的插件。 | 插件可能执行代码并访问本地文件… |
| `plugins.uninstall.title` | Uninstall "%{name}" and its files? | 确定卸载“%{name}”及其附属文件？ | 确定卸载"X"(及其附属文件)吗？ |
| `plugins.uninstall.confirm` | Uninstall | 卸载 | — |
| `plugins.ui_tree.invalid` | Plugin interface could not be rendered. | 插件界面描述无效，无法渲染。 | 工具界面加载失败，请停止后重试：{0} |

- **Tests**　`crates/ui/tests/plugins_ui.rs`: cover valid `UiTree` rendering and button/input `UiEvent` callbacks, over-depth (17 levels) and over-node-count (513 nodes) trees being rejected and showing the degradation card, and installation and uninstallation cancellation not calling `app`.
- **Completion conditions**　`cargo test -p ui --test plugins_ui --locked` is fully green.

---

### UI-24 FFmpeg and local model settings

- **Purpose**　After `media` and `local-models` and their `app` assembly are delivered, implement the FFmpeg and local model management UI under the settings "Plugins" tab, plus the live local model status at the bottom of the home sidebar and the voice input microphone entry.
- **Prerequisites**　Wave 4b; [media](../modules/media.md) and [local-models](../modules/local-models.md) and their `app` assembly have passed acceptance. Read `master:apps/web/src/components/settings/panels/pluginMarket/ffmpeg.vue` and `master:apps/web/src/components/settings/panels/pluginMarket/localModels.vue`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/settings/media_and_local_models.rs` | Modify | `FfmpegSettingsTab` (`ffmpeg.mode`/`ffmpeg.source`, status, recheck, channel download and cancellation, stage progress byte counts, advanced paths) and `LocalModelsSettingsTab` (ONNX Runtime / whisper.cpp status, missing dependency hints, channel download, file import, delete confirmation) |
| `crates/ui/locales/local_models.yml` | Modify | FFmpeg detection/channel/stage progress/advanced paths and local model management entries (a dedicated locale file with zero conflicts with `UI-22`/`UI-23` in the same wave) |
| `crates/ui/tests/settings_local_models.rs` | Create | FFmpeg detection/download cancellation/switching system paths, local model download progress and cancellation, local model deletion confirmation and cancel, integration with `AppState::local_model_status()` / `is_asr_ready()` |

- **Interface**

```rust
pub struct FfmpegSettingsTab { }
pub struct LocalModelsSettingsTab { }
```

- **Steps**
  1. `FfmpegSettingsTab`: status tag (detection failed / detecting / ready / setup needed), "Recheck", download channel selection (common channel / more accelerated channels), "Download & install / Reinstall / Retry install" and "Cancel" while downloading, stage progress (waiting to download → downloading → verifying → installing → done/failed/cancelled, with monospaced byte counts), advanced settings (runtime mode `auto`/`download`/`system` writing `["settings", "ffmpeg", "mode"]` and custom path `["settings", "ffmpeg", "source"]`).
  2. `LocalModelsSettingsTab`: subscribe to local model state in real time (ONNX Runtime, whisper.cpp and others), showing each item's status, size, missing dependency hint, progress bar, split download button (with channel selection), local file import and delete confirmation (an `AlertDialog` naming the model, with cancel not calling `app`).
  3. The sidebar footer status (`UI-5`) and the AI composer voice button (`UI-15b`) already subscribe reactively to `AppState::local_model_status()` and `AppState::is_asr_ready()` in waves 2/4b; this task only needs to ensure install/delete/download actions refresh state through `app`, and **does not modify** `shell/root.rs` or `agent/composer.rs`.
- **Cautions and pitfalls**
  - Never introduce an online model marketplace dialog (`modelInstallDialog` is explicitly not migrated); manage only the local runtimes and model directories within the `local-models` specification.
- **Logging**　Log `logging::info!(action = "local_models.download" | "local_models.delete" | "ffmpeg.install", cancelled)`.
- **i18n**　Fill in `crates/ui/locales/local_models.yml`:

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `local_models.ffmpeg.title` | FFmpeg | FFmpeg | FFmpeg |
| `local_models.ffmpeg.recheck` | Recheck | 重新检测 | 重新检测 |
| `local_models.ffmpeg.install` | Download & install | 下载并安装 | 下载并安装 |
| `local_models.ffmpeg.mode` | Runtime mode | 运行方式 | 运行方式 |
| `local_models.ffmpeg.custom_path` | Custom path | 自定义路径 | 自定义路径 |
| `local_models.title` | Local models | 本地模型 | 本地模型 |
| `local_models.download` | Download | 下载 | 下载 |
| `local_models.import` | Import file… | 导入文件… | 导入文件 |
| `local_models.missing_dep` | Missing dependency: %{dep} | 缺少依赖：%{dep} | — |
| `local_models.delete.title` | Delete local model "%{name}"? | 确定删除本地模型“%{name}”？ | — |
| `local_models.delete.confirm` | Delete | 删除 | 删除 |

- **Tests**　`crates/ui/tests/settings_local_models.rs`: cover FFmpeg download stage transitions and cancellation, missing dependency display for local models, local model deletion cancellation not calling `app`, and download/ready states correctly reflected through `AppState` to `local_model_status()` and `is_asr_ready()`.
- **Completion conditions**　`cargo test -p ui --test settings_local_models --locked` is fully green.

---

### UI-25a Panorama, lighting and multi-angle offscreen preview

- **Purpose**　Wire interactive offscreen preview and panorama framing into the image node tool entries, ensuring the original image can still be viewed without a GPU.
- **Prerequisites**　Waves 4b, `UI-F` and [app U15](app.md#u15-offscreen-scene-preview-and-framing). Read `master:packages/nodes/imageNode/src/{imagePanorama.ts,imageLighting.ts,imageMultiAngle.ts,usePanoramaCapture.ts}` and [scene](../modules/scene.md#device-and-preview-readback).
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/canvas/nodes/basic.rs` | Modify | Make the image node's existing panorama, lighting and multi-angle buttons open the corresponding tools |
| `crates/ui/src/canvas/nodes/scene_nodes.rs` | Modify | The three preview inputs, visibility and `LiveFrameSurface` binding; the panorama capture call |
| `crates/ui/locales/scene.yml` | Modify | The three offscreen previews, capture and degradation entries |
| `crates/ui/tests/scene_preview.rs` | Create | Visibility, errors and capture interactions |

- **Interface**　Through `AppHandle::render_scene_preview` / `start_scene_capture`, construct `app::scene_view::ScenePreviewRequest` / `SceneCaptureRequest`. Preview entities provide shared pixels through `PreviewFrame::shared_rgba8`.
- **Steps**
  1. Assemble the corresponding panels at the image node's three tool entries. The tools keep the legacy mouse and keyboard operations. Request a frame for the current node and preview parameters through `app`, using the real visible area, zoom tier and editor state to decide whether to issue it.
  2. At most one in-flight render request and one latest pending parameter set per view; camera or lighting changes overwrite the pending parameter set. Cancel the in-flight request and remove the dynamic image on source change, node removal, tool close or leaving the effective viewport. Scenes that remain visible keep the last valid frame and present new frames by request sequence number; when `scene.preview_busy`, keep the picture and request again on the next parameter change or when the user triggers "Retry". If there is no valid frame yet, show a retryable state without continuous polling.
  3. Capture calls `start_scene_capture`, showing progress and cancellation. Refresh nodes only after `app` completes file publication and the canvas batch; dimensions and counts are decided by the capture contract. When a GPU is unavailable, keep the original image, current parameters and scene data.
- **Cautions and pitfalls**　Preview is read-only. Saving control changes and capture go through the existing canvas edit and new task interfaces respectively. The CPU frame path is used; TrumanMap window state is irrelevant to this task.
- **Logging**　Log the stable code of preview degradation and the capture elapsed time. Frame counts are `trace`, without logging pixels, paths or prompts.
- **i18n**　`scene.gpu_unavailable` (en: 3D preview is unavailable on this GPU., zh-CN: 当前 GPU 无法提供 3D 预览。); `scene.capture` (en: Capture views, zh-CN: 截取视角); reuse the existing panorama, lighting and camera entries. Cover the [scene stable codes](../modules/scene.md#events-and-errors) in `scene.yml` and test that both languages match.
- **Tests**　Verify the request shapes of the three tools, that rapid adjustments keep only the latest pending parameters, that late frames do not overwrite a new source, that shrinking or hiding cancels immediately, that busy and missing-frame states keep the previous frame, that an unavailable GPU keeps the original image, and that a successful capture refreshes the target canvas while a cancel adds no nodes.
- **Completion conditions**　`cargo test -p ui --test scene_preview --locked` is fully green. Verify the three preview types, continuous adjustments and capture in a real window, and record resource usage per [real window performance](../../../issues/ui-real-window-performance.md).

---

### UI-25b TrumanMap blockout previs entry

- **Purpose**　Complete the launch, scene management and export integration of the real TrumanMap editor from the home page and canvas, preserving legacy scenes and references.
- **Prerequisites**　Wave 4b and [app U16](app.md#u16-white-model-preview-sessions-and-canvas-assembly). The Bevy companion program is accepted per the [TrumanMap specification](../modules/trumanmap.md#process-and-window). Read `createScene`, `renameScene` and `generate` in `master:apps/web/src/pages/home/pages/trumanMap/index.vue` and `sceneFilePath`, `openEditor` and `writeSceneText` in `master:packages/nodes/trumanMap/src/index.vue`.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/home/home.rs` | Modify | Wire the `UI-6` home form and the "My blockout scenes" list |
| `crates/ui/src/canvas/nodes/truman_map.rs` | Modify | Node cover, edit entry and export feedback |
| `crates/ui/locales/home.yml` | Modify | Blockout previs operations, editor unavailable and failure messages |
| `crates/ui/tests/truman_map.rs` | Create | Interaction gating for the home page, nodes, launch and export |

- **Interface**　Use U16's scene list, creation, rename, registration removal, `open_truman_studio` and `start_truman_export`. Update the active editor state with `AppEvent::TrumanStudioChanged`, and read `AppHandle::truman_studio_state` when the subscription recovers. List updates and original canvas output follow the corresponding commit results respectively.
- **Steps**
  1. Pass the description, aspect ratio, duration and reference images to the creation request per the `UI-6` form. After choosing a folder, `app` validates the empty directory and submits `白模预演.json` (blockout previs scene file). Opening, renaming and removing registrations from the list call the same service; removing a registration keeps the project files.
  2. The home page and canvas call the same edit launch entry. The cover is read through `AppHandle::truman_cover` as an available static PNG, falling back to the scene icon when there is no cover; the cover query does not start the editor. Show launch and close feedback; when not enabled, when the process fails to start or when the GPU is unavailable, keep the current scene entry and the legacy references. Handle state events only for the current session ID; when the companion window closes actively or exits abnormally, collapse the current running state and show a recoverable error without polling the process.
  3. Subscribe to export task state. Distinguish previs MP4, shot table and storyboard results per U16, and refresh the original canvas only when the real task succeeds. Do not write old export results into a new canvas when switching projects; cancellations and abnormalities keep the draft.
- **Cautions and pitfalls**　`ui` does not start Bevy and does not directly operate scene files and assets. When no companion program is available, show only a capability hint and do not count the degraded state as delivered.
- **Logging**　Log entries, stable error codes, task identifiers and elapsed times. No scene paths, dialogue or prompts.
- **i18n**　`home.truman.open_editor` (en: Open scene editor, zh-CN: 打开场景编辑器); `home.truman.unavailable` (en: The scene editor is unavailable., zh-CN: 场景编辑器暂不可用。); scene validation, save and export failures are mapped per [trumanmap stable codes](../modules/trumanmap.md#events-and-errors), kept in sync in both languages and parameters in `home.yml`.
- **Tests**　Verify creation parameters, non-empty directory errors, registration removal preserving files, focusing an existing session, process failure and retry, export cancellation and original canvas ownership.
- **Completion conditions**　`cargo test -p ui --test truman_map --locked` is fully green; the real companion program completes opening a legacy scene, saving, exporting to the specified canvas and process reclamation on all three platforms. When evidence for a target platform is missing, record it per [platform and release acceptance](../../../issues/ui-platform-verification.md).

---

### UI-26 Native menus, window state, single instance, protocol links and the packaging/update UI

- **Purpose**　Complete the native desktop integration: a cross-platform native menu bar (strictly `cx.set_menus` after `cx.bind_keys`), window geometry restoration and off-screen clamping, the close-unsaved prompt, single instance and `openflow://` cold/warm start queueing, and the app update UI per installation channel. Release scripts and signed artifacts are tracked by [release acceptance](../../../issues/ui-platform-verification.md).
- **Prerequisites**　Wave 4b; first resolve the single-instance IPC choice in [UI specification open questions](../modules/ui.md#open-questions). Read `master:apps/desktop/src/{index.ts,protocol.ts}` and [migration plan §3.2](../MIGRATION_PLAN.md#32-distribution-and-legacy-data-directories).
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/src/shell/menu_and_window.rs` | Modify | `install_native_menus` (`cx.set_menus` after `cx.bind_keys` + Windows/Linux `AppMenuBar` fallback), window position/size/fullscreen restoration (minimum 960×600 and clamping to the current display), close-unsaved confirmation guard, single-instance forwarding and `openflow://` queue, per-channel update check and hint UI |
| `crates/ui/src/main.rs` | Modify | Wire the single-instance check (a second instance forwards arguments and `openflow://` links and then exits immediately with code 0) |
| `crates/ui/locales/menu.yml` | Modify | Native menus (Openflow / File / Edit / View / Window / Help), close-window save confirmation, update channels and `.deb` package manager hint entries |
| `crates/ui/tests/desktop_integration.rs` | Create | `bind_keys` before `set_menus` and menu rebuilding on language switch, off-screen window geometry clamped back to the display, minimum size 960×600, cold-start `openflow://` queued until the home page is ready then dispatched, closing a window with unsaved documents showing the three-way confirmation, `.deb` channel showing the system package manager hint |

- **Interface**

```rust
pub fn sync_keymap_and_menus(
    prefs: &crate::state::UiPreferences,
    cx: &mut gpui_kit::App,
);

pub fn clamp_window_bounds(
    saved: crate::state::WindowGeometryState,
    displays: &[gpui_kit::Bounds<gpui_kit::Pixels>],
) -> gpui_kit::Bounds<gpui_kit::Pixels>;
```

- **Steps**
  1. Fill in all `pub(crate)` stubs that `UI-1` pre-declared in `crates/ui/src/shell/menu_and_window.rs` (without modifying `ui.rs`): `sync_keymap_and_menus` re-calls `cx.bind_keys(...)` **first** and then `cx.set_menus(...)` on every startup and whenever the user changes shortcuts in settings or switches `ui.language` (Windows/Linux update `AppMenuBar` in sync), ensuring the shortcuts shown on the right of menu items never drift from actual key behavior; all menu items dispatch exactly the same GPUI `Action` as the toolbar or context menus.
  2. Window geometry: restore position, size and fullscreen flag from `ui.window` at startup, with `clamp_window_bounds` guaranteeing a minimum of 960×600 and the title bar inside the visible area of the current online display; write window move/resize to `ui.window` with debouncing.
  3. Window close guard: capture window close events; if there are unsaved documents or a failed canvas save, show a three-way dialog ("Save", "Don't save", "Cancel"), where cancel stays in the window and the rest execute `App::shutdown` with bounded log flushing before exiting (no tray residency).
  4. Single instance and `openflow://` links: check the single-instance lock/IPC at startup, and a second instance forwards `CliArgs` and `openflow://` links to the already running instance, exiting with code 0 only after receiving an acknowledgment. Report an error when unacknowledged; the running instance cancels minimization and activates its window. Cold-start links queue until the home page and `AppState` are ready and are then dispatched in order. Show a hint when plugin assembly is not yet available; real installation goes through business validation and user confirmation after `UI-23` and `app` assembly are ready.
  5. Update UI: distinguish macOS DMG/tar.gz, Windows NSIS, Linux AppImage and Linux `.deb` per [migration plan §3.2](../MIGRATION_PLAN.md#32-distribution-and-legacy-data-directories) (`.deb` hides in-app downloads and shows only system package manager upgrade instructions); show the current data directory in "About" and support the coexistence hint for a legacy data root.
- **Cautions and pitfalls**
  - `cx.set_menus` snapshots the key map at the moment of the call: if `cx.bind_keys` is called after `cx.set_menus`, native menus will neither show nor respond to shortcuts.
  - After an external display is unplugged, `ui.window` may record off-screen coordinates; `clamp_window_bounds` must fall back to the centered area of the primary display.
- **Logging**　Log `logging::info!(action = "window.close", unsaved_prompted)` and `logging::debug!(action = "protocol.queued", count)`; never log the raw `openflow://` URL content.
- **i18n**　Fill in `crates/ui/locales/menu.yml`:

| Key | en | zh-CN | Reused legacy key |
|---|---|---|---|
| `menu.file` | File | 文件 | — |
| `menu.edit` | Edit | 编辑 | 编辑 |
| `menu.view` | View | 视图 | — |
| `menu.window` | Window | 窗口 | — |
| `menu.help` | Help | 帮助 | 帮助 |
| `menu.quit` | Quit Openflow | 退出 Openflow | — |
| `window.close.unsaved_title` | Save changes before closing? | 关闭前是否保存更改？ | — |
| `window.close.save` | Save | 保存 | 保存 |
| `window.close.dont_save` | Don't save | 不保存 | — |
| `update.check` | Check for updates | 检查更新 | — |
| `update.deb_managed` | Updates are managed by your system package manager. | 当前安装由系统包管理器管理，请通过系统更新升级。 | — |

- **Tests**　`crates/ui/tests/desktop_integration.rs`: cover off-screen coordinate clamping and the minimum 960×600, switching the language calling `sync_keymap_and_menus` to update menu labels, cold-start `openflow://` queues not dispatching before ready and dispatching in order after ready, installation being forbidden when plugins are not assembled, the results of a second instance forwarding successfully and not receiving an acknowledgment, clicking "Cancel" not closing when the window has unsaved edits, and `.deb` channel copy assertions.
- **Completion conditions**　`cargo test -p ui --test desktop_integration --locked` is fully green.

---

### UI-27 Final acceptance, static scanning and all-platform verification

- **Purpose**　Verify real business integration, source static rules, the dual performance budgets, and prototype and platform behavior. Use the same regression checks to verify delivery for the first round and after wave 5 integration.
- **Prerequisites**　The first round requires waves 0–4b and `UI-26` to be complete, and the `app` interfaces used and `node-graph` T10 to be accepted. Operations of `UI-20` that are not yet assembled are verified as unavailable hints. Full acceptance also requires wave 5 to be complete; the follow-up verification of real connector operations is in [connector integration](../../../issues/app-connectors-integration.md).
- **Files**

| Path | Action | Notes |
|---|---|---|
| `crates/ui/tests/e2e_acceptance.rs` | Create | Real `app` (no fake business modules, only fake providers and temporary directories) + real `CanvasSession` + real clipboard token integration: cross-project paste rejection, expired tokens, Alt-drag copy with same-batch undo, pre-measurement layout, disk conflict reload, last canvas protection, 1000-node workload counts, million-character streaming workload counts, 85%/100%/125% `rem` scaling (14 px baseline) preserved after theme switches with aligned spines, `reduced_motion` degradation and zero idle repaint checks |
| `crates/ui/tests/style_hygiene.rs` | Create | Static scan of `crates/ui/` asserting: zero `mod.rs` files, no `#xxxxxx`/`rgb(`/`rgba(`/`hsla(` color literals, no unregistered bare `px(`, no self-built animation timers outside `motion.rs`, no `std::fs`, no `println!`/`eprintln!`/`dbg!`, no code comments, and no misuse of `Link` inside the app |

- **Interface**　No new public or internal APIs.
- **Steps**
  1. Write `crates/ui/tests/e2e_acceptance.rs` covering all the real integration items listed in [`issues/canvas-app-ui-integration.md`](../../../issues/canvas-app-ui-integration.md) (clipboard token expiry/cross-project/undo, drag-copy same-batch undo, layout and cancellation before measurement completes, disk conflict reload, last canvas protection) plus the full user journey (A5 → A4 create → B1 canvas edit/run/B3 check → C1/C3 document edit/conflict → C4/C7 asset drag-in → AI assistant streaming/approval/question → D settings change theme scale and persist).
  2. Write `crates/ui/tests/style_hygiene.rs` to perform the source static scan, and add `insta` layout snapshots once key view structures stabilize.
  3. Run all automated commands and the dual performance benchmarks in [§7 Final acceptance](#7-final-acceptance) (`canvas_bench`, `chat_bench`), recording real machine frame times and cold start times.
  4. Check light and dark screenshots and manual platform tests per the [§7 coverage](#7-final-acceptance), recording the test environment, frame IDs, results and items lacking evidence.
  5. If all integration items pass, close and archive [`issues/canvas-app-ui-integration.md`](../../../issues/canvas-app-ui-integration.md) per `issues/AGENTS.md`.
- **Cautions and pitfalls**
  - `style_hygiene.rs` allows `px(...)` only for allowlisted physical geometry constants (canvas world coordinates, 1 px hairlines, the minimum window size 960×600, the base font size `style.font.size_md.as_f32() * scale / 100.0`) and reports everything else as an error; it also asserts that no `mod.rs` files exist under `crates/ui/` and that no self-built animation loop timers exist outside `motion.rs` in the view layer.
  - Report automated tests and real-hardware manual evidence separately; headless tests must not be passed off as real-device IME or rendered pixel verification.
- **Logging**　No new business logging (test files verify as needed that logs contain no secrets, paths or user content).
- **i18n**　No new entries (the `i18n.rs` tests perform the final full scan of keys and error codes).
- **Tests**　`crates/ui/tests/e2e_acceptance.rs` and `crates/ui/tests/style_hygiene.rs`.
- **Completion conditions**　Verify per the §7 coverage and report truthfully. Only report acceptance for a scope when the required evidence is complete and all checks pass.

## 7. Final acceptance

The first round and full delivery share the commands and performance budgets below. The first round is based on waves 0–4b, `UI-26` and their dependencies, running each task's completion conditions one by one. After wave 5 merges, run the completion conditions of `UI-F`, `UI-22`–`UI-24`, `UI-25a` and `UI-25b`, then rerun all commands and manual checks in this section.

| Acceptance item | First round | After wave 5 merges |
|---|---|---|
| Prototypes | Check light and dark screenshots of A1–A8, B1–B3, C1–C5, C7–C11, D1–D33, D35–D37, 114 frames in total. Operations of D5/D9 that are not assembled are verified as clear unavailable hints, and prototype differences are recorded. | Additionally check C6's light and dark screenshots, ensuring all 116 frames have comparison records; recheck existing frames affected by new capabilities. |
| Dependencies not ready | Verify that the C6 entry, media nodes, plugins, FFmpeg/local models, 3D and blockout previs degrade per specification and that node and project data remain unchanged. | Verify real media, plugins, local models, 3D and blockout previs; follow up on wired operations per the connector integration issue. |
| Real environment | Run the thousand-node canvas and million-character conversation dual benchmarks, and complete the three-platform manual test of the first-round features. | Rerun the dual benchmarks and the affected manual test paths. |

When a real window, prototype access or target platform is missing, report the pending verification items within the scope of [real window performance](../../../issues/ui-real-window-performance.md), [prototype comparison](../../../issues/ui-prototype-verification.md) and [platform and release acceptance](../../../issues/ui-platform-verification.md) respectively. Automated test passes can be recorded independently; when manual evidence is missing, the corresponding acceptance item remains pending.

Run the following commands and confirm all exit with code 0:

```sh
cargo fmt --check
cargo build -p ui --locked
cargo clippy -p ui --all-targets --locked -- --deny warnings
cargo test -p ui --locked
cargo tree -d -p ui
cargo metadata --locked --no-deps --format-version 1
cargo run -p ui --release --example canvas_bench -- --nodes 1000 --edges 3000 --bench --check-budget
cargo run -p ui --release --example chat_bench -- --chars 1000000 --rate 6000 --bench --check-budget
git diff --check
```

Completion conditions checklist (corresponding to [migration rules › Completion conditions](../AGENTS.md#completion-conditions-delivered-in-isolation) and [ui specification › Acceptance and tests](../modules/ui.md#acceptance-and-tests)):

| Acceptance dimension | Proving command or test |
|---|---|
| Contracts and dependency boundaries | `cargo metadata --locked --no-deps --format-version 1` verifies that `ui`'s direct workspace dependencies are only `app`, `logging`, `theme`, `node-graph` and `rich-text`; `cargo tree -d -p ui` confirms GPUI comes from a single source and version |
| Formatting, lint and zero warnings | `cargo fmt --check`, `cargo clippy -p ui --all-targets --locked -- --deny warnings` |
| Static hygiene and design rules | `cargo test -p ui --test style_hygiene --locked` (zero `mod.rs`, zero hardcoded colors, zero non-geometry `px(`, zero animation timers scattered in views, zero `std::fs`, zero comments, no misuse of `Link`) |
| Localization completeness | `cargo test -p ui --test i18n --locked` (all `t!` keys, all business stable error codes `error.<code>`, all stage codes `task.stage.<code>`, consistent placeholders, no `...`, no Chinese in English) |
| All-screen features, motion and interaction scripts | `cargo test -p ui --locked` (covering the screens and degradations within the delivery scope, focus and Escape, IME `TestInput` composition, 85%–125% `rem` scaling, scale preserved across theme switches, `reduced_motion` degradation and zero idle repaint, cancellation and delete confirmation) |
| Canvas 1000-node + reference performance | `cargo test -p ui --test canvas_projection --locked` + `canvas_bench --nodes 1000 --edges 3000 --bench --check-budget` (p95 ≤ 16.7 ms, p99 ≤ 33 ms, first frame ≤ 500 ms, per-command projection ≤ 2 ms, select-all ≤ 50 ms) |
| AI million-character streaming performance | `cargo test -p ui --test agent_transcript --locked` + `chat_bench --chars 1000000 --rate 6000 --bench --check-budget` (streaming, scrolling and keypresses p95 ≤ 16.7 ms, open to last screen ≤ 300 ms, zero streaming notifications to the composer) |
| Real `app`/`canvas` integration | `cargo test -p ui --test e2e_acceptance --locked` (covering all gaps in [`issues/canvas-app-ui-integration.md`](../../../issues/canvas-app-ui-integration.md)) |
| Visual and three-platform manual tests (outside CI) | Check light and dark frames per this section's scope; record real-hardware macOS / Windows / Linux IME Pinyin composition, high DPI, native menus, shortcuts, protocol links, single instance and packaged install/upgrade/uninstall results |

## 8. Open questions

This task specification does not repeat open design questions; pending items for the app store, API key storage, `cargo-packager` update artifacts and 3D texture sharing are maintained by [ui module specification › Open questions](../modules/ui.md#open-questions).
