# Openflow Common Patterns

This document specifies interaction patterns that recur across screens: search, filtering, and sorting; long lists; multi-selection and bulk actions; drag and drop; undo and redo; shortcuts and the command palette; context menus; long tasks and queues; AI conversations; text rendering; first run; error categories; file selection; badges and tags; identity marks; illustrations; charts; canvas interaction; multiple windows; and performance budgets. Component selection and state rules are in [Interaction Guidelines](UX_GUIDELINES.md), media-specific rules in [Media Presentation](MEDIA.md), copy and data formats in [Copy and Formatting](WRITING.md), and scenario lookup in [the design documentation index](README.md).

## Search, Filtering, and Sorting

| Item | Rule |
| --- | --- |
| Position | Page-level at the far left of the filter bar ([Page Layout · Toolbars](LAYOUT.md#toolbars)); panel-level at the top of the panel, full width; global search goes through the command palette `Cmd/Ctrl+K` and quick open `Cmd/Ctrl+P` (`shell/menu_and_window.rs:39-40`) |
| Focus | `Cmd/Ctrl+F` focuses the search field of the current region; in the document area it is in-document find |
| Timing | Local data filters as you type with a 180 ms debounce (`home/assets.rs:35`); remote queries debounce 300 ms and show a Spinner at the end of the field |
| Match highlight | Matching fragments in results use weight 500 + `text.primary`, the rest `text.secondary`; no background highlight (the background is reserved for selection) |
| Clear | A clear button appears at the end when there is content; `Esc` clears first, a second `Esc` blurs |
| Filters | Mutually exclusive type filters use SegmentedControl (≤ 5 items) or Select; stackable conditions are listed on the second row of the filter bar as Tags, each removable, with "清除全部" (Clear all) at the end |
| Sort | Select showing the current sort name; direction is included in the option ("最近修改" (Recently modified), "名称 A–Z" (Name A–Z), "大小" (Size)), with no separate direction button; asset sort options in `crates/app/src/contracts.rs:2035-2039` |
| Count | Use one result count. The Projects header badge shows the total, or visible / total while filtering, including `0 / 24`. Omit it when no projects are registered. See `home/projects.rs` · `project_count`. |
| Memory | Filters, sorting, view, and density persist per page; the search term does not persist |
| URL-like state | Returning to a page restores filters, sorting, and scroll position ([Page Layout · Scrolling](LAYOUT.md#scrolling-and-sticky-elements)) |

## Long Lists and Pagination

| Scale | Rule |
| --- | --- |
| ≤ 200 items | Normal rendering |
| > 200 items or long content with variable row heights | Virtualization: equal-height rows `uniform_list`, variable heights `list` + `ListState` (`gpui-pre-0.3.15/src/elements/list.rs:24`, `:313`), tables use Kit `DataTable` |
| Local collections (projects, assets, files, logs) | Always load on scroll, never paginate; when the data source is batched, fetch the next batch one screen from the bottom (assets page `load_more`, `home/assets.rs:373`), showing a one-line Spinner at the end of the list while loading |
| Remote paginated APIs | Also implement as load-on-scroll; Kit `Pagination` is only for remote results where users need to jump to page N (no such screens currently) |

- Projects virtualizes both grid and list rows (`home/projects.rs` · `render_grid_entries` and `render_list_entries`).
- Selection, focus, and expansion state are saved by domain ID, not row number, and survive data refreshes.
- When new data is inserted at the top of the list and the user has scrolled down, do not move the visible content; show an "N 个新项目" (N new projects) button at the top.

## Multi-Selection and Bulk Actions

| Item | Rule |
| --- | --- |
| Enter | `Cmd/Ctrl` + click toggles a single item; `Shift` + click selects a contiguous range; `Cmd/Ctrl+A` selects all current filter results; marquee on empty grid space |
| Exit | `Esc`, clicking empty space, or after the action completes |
| Display | The filter bar is replaced by a SelectionBar: "已选 12 项" (12 selected) + "取消选择" (Deselect), bulk actions on the right; selected item visuals in [Interaction Guidelines · Interaction States](UX_GUIDELINES.md#interaction-states) and [Media Presentation · Selection](MEDIA.md#selection-and-multi-selection) |
| Bulk actions | Only actions available for all selected items appear; dangerous actions farthest right, separated from the others by a divider |
| Confirmation | Undoable bulk deletes use HoldToConfirmButton with the count in the label: "按住删除 12 个素材" (Hold to delete 12 assets); non-undoable ones use AlertDialog with the count and scope in the title |
| Result | On partial failure, Toast: "已删除 10 个，2 个失败" (Deleted 10, 2 failed) + "查看" (View); "View" opens the failure list with reasons |
| Across pages | When filter conditions change, keep still-visible selected items, remove invisible ones, and update the count in the SelectionBar |

## Drag and Drop

| Item | Rule |
| --- | --- |
| Drag threshold | Dragging starts after 4 px of movement after pressing, to avoid accidental clicks |
| Preview | A scaled-down copy of the dragged object (media 64 × 64, rows = an 80% opacity copy of the row itself); a count badge in the top-right when multiple items |
| Original position | The dragged object drops to 40% opacity in place until dropped |
| Sort insertion line | 2 px `accent.default` line with 4 px dots at both ends; in trees the insertion line is indented to the target level |
| Drop into container | The target container gets an `accent.subtle` background + 1 px `accent.default` stroke; hovering over a collapsed folder for 600 ms expands it automatically |
| Auto-scroll | Auto-scroll when the pointer enters within 32 px of the scroll container edge, faster the closer to the edge (gpui-base `auto_scroll.rs`) |
| Cancel | `Esc` or dropping on an invalid area: the preview returns to its original position with `motion.normal` (disappears immediately under reduced motion), with no changes made |
| Result | Dropping takes effect immediately and is undoable; after moving across containers, the Toast includes "撤销" (Undo) |
| Keyboard alternative | Every drag and drop operation has a menu or shortcut alternative: "移动到…" (Move to…), `Alt+↑/↓` to reorder, the tab strip context menu "向左移动 / 向右移动" (Move left / Move right) |

External file drag-in, drag-out, and media-related targets are in [Media Presentation · Drag and Drop](MEDIA.md#drag-and-drop). Tab strip drag reordering and the menu items share `TabStripModel::move_tab` (`workspace/tabs.rs`); moving a tab never changes which tab is active.

## Undo and Redo

| Item | Rule |
| --- | --- |
| Scope | XML, Markdown and canvas changes inside a project share one session-level undo stack ([rules](../architecture/modules/project-model.md#project-transactions-wal-and-session-undo)). While focus is inside a text editor, `Cmd/Ctrl+Z` undoes only that editor's own history (including IME composition); after focus leaves, that text edit counts as one step in the project stack. Controls outside the project (settings, dialog input fields) keep their own local history. |
| Shortcuts | `Cmd/Ctrl+Z` undo; `Cmd/Ctrl+Shift+Z` redo; Windows / Linux additionally `Ctrl+Y` |
| Menu label | States the action to be undone: "撤销 删除 3 个节点" (Undo delete 3 nodes); when not undoable, shows "无法撤销" (Can't undo) and is disabled |
| Grouping | One user intent is one step: a node drag, a bulk delete, a "create and attach"; all file changes within one AI assistant turn merge into one step. Accepting a prompt-help proposal is one project step: the node prompt write, undoable from the standard Undo toast or project undo, and undoing it leaves the conversation unchanged. |
| Destructive actions | Execute directly and show an 8 s undo Toast (timing pauses on hover, longer than the ordinary 5 s Toast, `design/toast.rs:21`); after the Toast disappears, `Cmd/Ctrl+Z` still undoes |
| Not undoable | Deleting disk files outside the system trash, clearing logs, removing provider keys: use AlertDialog stating "此操作无法撤销" (This can't be undone) |
| Version history | Version history shows Git checkpoints and restores a file or the whole project; an app restore is itself undoable. The conversation history entry is separate. |

## Keyboard Shortcuts and Command Palette

### Shortcut Display

- Use Kit `Kbd` with registered action bindings for shortcuts. The palette footer uses fixed key labels for navigation, activation and dismissal.
- Menu items show it right-aligned at the end; in Tooltips write "name ⌘K" with one space between name and keys.
- macOS uses symbols (⌘ ⇧ ⌥ ⌃), other platforms use "Ctrl+Shift+K"; do not mix them on the same screen.
- Shortcut conflict rules are in [Page Layout · Multi-Panel Focus](LAYOUT.md#multi-panel-focus): while a text input has focus, text editing shortcuts take precedence.

### Command Palette Entries

| Item | Rule |
| --- | --- |
| Coverage | Every menu command, every command with a shortcut, and every settings section has a palette entry |
| Grouping | Separate result groups with spacing and a single heading per group. |
| Right side | Show the bound shortcut in a keycap or the relative path for file results. |
| Naming | Use a verb and object, such as Toggle sidebar or Open settings. |
| Unavailable | Commands that do not apply to the current context do not appear; applicable but temporarily unavailable commands show as disabled with the reason in the subtitle |
| Search | Matches name, aliases (e.g. "主题" (Theme) matches "外观" (Appearance)), and English names, regardless of Chinese or English input |

## Context Menus

Content order is fixed, with dividers between groups:

1. Primary actions: open, edit, run
2. Clipboard: cut, copy, paste, duplicate
3. Object-specific: for nodes "断开连接" (Disconnect), "转为…" (Convert to…); for assets "添加到画布" (Add to canvas), "设为封面" (Set as cover)
4. Organize: rename, move to…, add to group
5. Show: show in Finder, copy path
6. Dangerous: delete (`status.danger` text), always last

Rules:

- No more than 12 items; submenus are only one level, with ≤ 8 items.
- The context menu is a shortcut entry; every item must be findable elsewhere ([Interaction Guidelines · Component Selection](UX_GUIDELINES.md#feedback-and-overlays-choose-the-lightest-surface-that-works)).
- Items that do not apply to the object are hidden; applicable but temporarily unavailable items are disabled.
- With multi-select, the context menu lists only actions that can run in bulk, with counts in labels: "删除 3 个节点" (Delete 3 nodes).
- Icon rules match [Design Language · Icons](DESIGN_LANGUAGE.md#icons): a group either all has icons or none.

## Long Tasks and Queues

| Duration | Feedback |
| --- | --- |
| < 300 ms | None |
| 300 ms – 2 s | Spinner inside the triggering control (MultiStateButton running state) |
| 2 – 10 s | Progress or stage name + cancel at the trigger |
| > 10 s | May go to the background: progress at the trigger, plus an entry in the status bar task entry; the user may leave the page |

| Item | Rule |
| --- | --- |
| Task entry | Open Background tasks from Tasks in the workspace status bar or the sidebar task entry. |
| Task Popover | The fixed header shows the active count, Clear completed and close. Esc dismisses the panel. Active tasks stay above recent tasks without visible group headings. Hide elapsed time for queued tasks and show `<1 s` / `<1 秒` below one second (`design/task_center.rs`, `locales/format.yml`). |
| Progress | Use determinate progress when a ratio can be computed; otherwise show only the stage name and elapsed time, never a fake percentage; show remaining time only when reliable |
| Queue | Shows "排队中 · 第 N 位" (Queued · position N); queue order can be reordered by dragging in the Popover (within the same provider) |
| Cancel | Immediately change the state to "正在取消…" (Cancelling…) and disable the cancel button; becomes "已取消" (Cancelled) once the provider confirms; cancelling does not ask for confirmation |
| Retry | Failed and interrupted tasks offer "重试" (Retry) with the original parameters; automatic retry is only for idempotent reads (fetching model lists), at most 3 times, after 1 s, 4 s, 10 s |
| Result needs review | Generation tasks titled "<type> · <node label>" explain whether the provider accepted the request and the billing risk, offer "再查一次" (Check again) only when a remote task id was saved and "忽略" (Dismiss) always, and open the project, reveal the node on its canvas and open it in the Inspector when clicked |
| Completion notice | Source visible: update only at the source (generation reveal); source invisible: Toast "视频已生成" (Video generated) + "查看" (View); app not in foreground: system notification ([Interaction Guidelines · Notifications](UX_GUIDELINES.md#notifications-banners-and-status)) |
| Closing the project | When tasks are running, ask "继续在后台运行 / 取消任务" (Keep running in background / Cancel tasks); if generation tasks continue, state is restored when the project is reopened (handling of `Interrupted` and `ResultUnknown` in [Media Presentation · AI Generation States](MEDIA.md#ai-generation-states)) |

## AI Conversations

| Item | Rule |
| --- | --- |
| Streaming text | Render Markdown block by block; closed blocks are not reflowed (`agent/transcript.rs:147`, `:194`); no blinking cursor at the end of the output; the message header shows a "生成中" (Generating) three-dot pulse |
| Auto-scroll | Follows new content while the user is at the bottom; stops following after the user scrolls up, with a "跳到最新" (Jump to latest) button appearing bottom right (24 circle, `ArrowDown`) |
| Thinking | ThinkingCard collapses to one line "思考了 12 s" (Thought for 12 s), `text.muted`, expandable; while streaming it shows "正在思考 · 5 s" (Thinking · 5 s) (`transcript.rs:37-44`) |
| Tool calls | One compact card per call: tool label + safe target when known + status dot. Collapsed summaries only expose file paths (read, edit, write, patch, directory and search tools) or a command-input session ID as the target (structured `Request input` rows keep their `Asked N questions` summary and question header); long targets elide from the leading edge so the file name stays visible and offer a tooltip with the full path or session ID. Commands, search patterns, URLs, arguments, and failure previews stay out of the collapsed summary. Expanding shows parameters, full commands, results, and errors (JSON in `Code`, collapsed over 12 lines); consecutive same-kind calls merge into "读取了 5 个文件" (Read 5 files) |
| References to project objects | Files, nodes, and assets mentioned in replies appear as link Chips; clicking locates them in the workspace; there is no web search currently, so no web citation format is designed |
| Model and usage | At the bottom of the input: model selection (name + provider icon), reasoning effort; the context usage ring (`agent/composer.rs:360`) turns `status.warning` above 80% |
| Cost | When the provider gives an estimate, show "约 ¥0.12" (About ¥0.12) before running (generation nodes already have an estimate label, `canvas/nodes/generation.rs:17-23`); show the actual value after completion; hide when no estimate is possible |
| Stop | The send button becomes "停止" (Stop) while generating (MultiStateButton); after stopping, the output so far is kept and marked "已停止" (Stopped) |
| Regenerate and edit | The last reply can be regenerated; user messages can be edited and resent, with the later conversation collapsed into "已替换的 N 条消息" (N replaced messages) |
| Errors | Show an InlineAlert where the reply should appear: what happened + next step; auth errors offer "打开供应商设置" (Open provider settings); rate limits show a countdown "32 s 后可重试" (Retry in 32 s), turning into a "重试" (Retry) button when it reaches zero; network errors offer "重试" (Retry) |
| Copy | Every reply and every code block has "复制" (Copy), using icon confirmation |
| Prompt proposals | In a generation node's Inspector, `AI help` proposes a complete prompt through the read-only `propose_prompt` tool and never writes the node file. A valid proposal appears as an inline word-level diff over the prompt editor, with reference chips preserved and added or removed spans tinted, with `Edit prompt` / `View changes`, `Discard`, `Refine` and `Accept`; an invalid proposal shows localized diagnostics with `Refine` and no `Accept`. Accept is the only write path and uses one project step. The Assistant renders the same proposal as a card with summary, status badge, collapsed diff and `Apply` / `Discard`. |
| Prompt-help sessions | Each generation node has one node-bound session file (`prompt-help-<node>.jsonl`) shared by the inline `AI help` bar and the Assistant, so `Open in Assistant` resumes the same conversation. The live prompt editor draft, including unsaved edits, is the base of every turn; a proposal is actionable only while the live prompt equals its captured base prompt, otherwise the diff shows a stale warning and disables `Accept`. Prompt-help runs use the restricted `ToolScope::PromptHelp` with no built-in, connector or mutating tools, and the inline bar queues turns locally while a run is active. |

## Text Rendering

| Content | Rule |
| --- | --- |
| Markdown | Kit `TextView` Markdown rendering (`agent/transcript.rs:305`); headings max out at `SectionTitle`, never larger than the page title; links and images are gated by host policy, with rejected paths and unauthorized remote addresses showing placeholders (`crates/ui/AGENTS.md` "Host-gated Markdown and media") |
| Code blocks | `surface.sunken` background, `radius.md`, `Code` font; language label + copy button at the top right; horizontal scroll without wrapping; collapsed beyond 24 lines with "展开全部" (Expand all) |
| Inline code | `Code` font + `surface.sunken` background, 4 left/right padding |
| Long text | Descriptions in cards and lists max 2 lines; in details, collapsed beyond 8 lines with "展开" (Expand) |
| Truncation | Names truncate at the end (`truncate()`); paths keep the file name and elide middle directories: "…/角色/主角.png", computed during formatting; every name that may be truncated offers a Tooltip with the full text |
| Selectable | Conversation content, logs, error details, and metadata values can be selected and copied; button and label text cannot |
| Numbers and times | See [Copy and Formatting · Data Formats](WRITING.md#data-formats) |

## First Run and Empty Projects

| Stage | Rule |
| --- | --- |
| Welcome (`welcome`) | Wizard archetype ([Page Layout · H](LAYOUT.md#h-wizard-and-onboarding)), E3 first step: a left-aligned Hero title and one sentence of value with a rounded 4:3 art card beside the content and no sidebar; the toolbar carries the language dropdown and Skip; subsequent steps: connect a model provider (skippable) → create the first project or open an existing folder |
| Skip | Every step can be skipped; after skipping model setup, the first generation attempt is guided to provider settings with an InlineAlert |
| Getting-started checklist | The activity column starts with the three-item "开始使用" (Get started) checklist in a content-sized panel: "连接模型" (Connect model), "创建项目" (Create project), "完成第一次生成" (Complete the first generation), with completed items checked; it disappears when all are done or the user closes it |
| Empty project | E3 empty state in the center of the canvas: curated empty-canvas studio art over a GenerativeArt fallback, a "从一句话开始" (Start with a sentence) input, and three starter template cards; disappears after the first node is added |
| Empty asset library | The whole grid area is a drop target, with a centered empty state: "把图片、视频、音频拖到这里" (Drag images, videos, and audio here) + "导入…" (Import…) |
| Celebration | First project creation and first successful generation, once each ([Design Language · Celebration](DESIGN_LANGUAGE.md#celebration)) |

## Error Categories

Errors are classified first, then the channel is decided ([Interaction Guidelines · Notifications](UX_GUIDELINES.md#notifications-banners-and-status)). Global blocking errors are managed by ErrorCenter (`crates/ui/src/state/errors.rs:53`, `:175` `blocking`).

| Category | Example | Channel | Recovery |
| --- | --- | --- | --- |
| Offline | No network | InlineAlert Warning at the top of the affected area (AI panel, model list); local features work as usual | Disappears automatically when the network returns; idempotent reads retry automatically |
| Provider auth | 401, invalid key | InlineAlert Danger where it happens | "打开供应商设置" (Open provider settings) |
| Rate limits and quota | 429, insufficient balance | InlineAlert Warning where it happens, with a countdown | "重试" (Retry) when the time comes; quota issues offer an "打开供应商控制台" (Open provider console) link |
| Server | 5xx, timeout | InlineAlert Danger where it happens | "重试" (Retry); after 3 consecutive failures, suggest checking the provider status |
| File permissions | macOS unauthorized folder access | InlineAlert Danger where it happens | "重新选择文件夹" (Choose folder again) (the system dialog requests authorization) |
| Missing files | Project folder was moved | Project card "找不到文件夹" (Folder not found) state (`locales/projects.yml` `projects.status.missing`) | "重新定位…" (Relocate…), "从列表移除" (Remove from list) |
| Disk space | Save failed | ErrorCenter blocking banner, persistent until resolved; unsaved changes stay in memory | "重试保存" (Retry save), "另存到…" (Save to…) |
| External modification | Document changed on disk | InlineAlert Warning at the top of the document | "重新载入" (Reload), "保留我的版本" (Keep my version) |
| Program error | Unexpected internal error | Toast Error + "复制详情" (Copy details) | The logs page can export a diagnostics bundle |

Rules: a failed save never loses data; error text never blames the user; technical details (error codes, `external_message`) are secondary text and copyable ([Copy and Formatting · Error Messages](WRITING.md#error-messages)).

## File and Folder Selection

| Item | Rule |
| --- | --- |
| System files | Always use system dialogs (`rfd::AsyncFileDialog` currently, `home/assets.rs:567`; GPUI also has `prompt_for_paths`, `gpui-pre-0.3.15/src/app.rs:2189`); never draw a custom system file browser |
| Default location | Remember the last directory per purpose (import assets, open project, export are remembered separately) |
| Type filters | Set extension filters by purpose; the dialog title states the purpose: "选择要导入的素材" (Choose assets to import) |
| Project assets | Use the in-app asset picker: Dialog `dialog_lg` or an anchored Popover, content MediaGrid 96 × 96 ([Media Presentation · Sizes](MEDIA.md#sizes)), search and type filter at the top, "添加 3 项" (Add 3 items) at the bottom when multi-select is supported |
| Path field | Read-only path text (middle-elided) + "选择…" (Choose…) button + "在访达中显示" (Show in Finder) icon button; error text below the field when the path is invalid |

## Badges, Counts, and Status Dots

| Element | Used for | Rule |
| --- | --- | --- |
| Status dot | Persistent state of an object (running, failed, connected) | 6 px (lists, tables) / 8 px (node header, `node_card.rs:26`); color from `status.*`; must have text or a Tooltip beside it |
| Count badge | Browse totals or quantities needing attention | Height 16, min width 16, horizontal padding 4, `Metadata` 10/14; neutral background `state.pressed`; use an `accent.default` background only when "the user must act"; over 99 shows "99+" |
| Inline count | Secondary totals such as the denominator after a filtered Projects badge | Muted text beside the badge |
| StatusBadge | Status in tables and details | See [Component Interfaces · StatusBadge](COMPONENTS.md#statusbadge-and-statusdot) |

A status dot and a count badge never appear on the same object at once; the concept of "unread" does not exist in Openflow, so no unread red dots are designed.

## Tags and Chips

| Kind | Appearance | Rule |
| --- | --- | --- |
| Filter Tag | Kit `Tag`, height 22, `surface.sunken` background, `Caption`, remove button at the end | Second row of the filter bar; collapses to "+N" beyond 6 |
| Mention Chip in input | Height 20, `accent.subtle` background, `accent.text` text, prefix icon | Files, nodes, and assets mentioned with `@`; deleted as a whole, not edited character by character |
| Category mark | 6 px `category()` color dot + text | Asset types, node types; never a full block of category-color background |
| Link Chip | Same as mention Chip, hover `state.hover` | References to project objects in AI replies |

Filter tags show at most three per row; the rest collapse to "+N" and expand in a Tooltip. Reference Chips in the editor and chat wrap naturally in document order, keeping every source range visible and selectable; behavior in [Reference sources and UI presentation](../architecture/modules/project-model.md#reference-source-and-interface-presentation).

## Identity Marks

Openflow is a local single-user app with no account avatars.

| Object | Mark |
| --- | --- |
| Workspace | Circular letter mark: first character of the name, `cover_gradient(workspace ID)` background, 24 (sidebar row) / 32 |
| Project | Project cover or CoverArt |
| Model provider | Provider logo 16 (`resources/logos`), or an initial-letter square when there is no logo |
| AI assistant | Openflow mark `logo_mark`, never a face or humanlike avatar |
| Connectors, plugins | Icon provided by the plugin; otherwise the type icon in `Tool` category color |

## Illustrations and Empty-State Art

- Illustrations use GenerativeArt or theme-paired curated studio art under `resources/art/` (paired Light/Dark, ≤ 1 MiB total) over a GenerativeArt fallback; other empty-state and placeholder graphics are generated by GenerativeArt from theme tokens ([Design Language · Generative Art](DESIGN_LANGUAGE.md#generative-art), [Icons and Illustrations · Illustrations](ICONOGRAPHY.md#illustrations)).
- Page-level empty state (E1 and above): 240 × 180 (`4:3`) curated art over a GenerativeArt fallback + title + description + one action.
- In-region empty states and E0 pages: only a 32 icon, no generated graphics.
- Only one empty state per screen has art.

## Charts

There are no chart screens currently. When usage, cost, or run statistics appear in the future:

- Use Kit `chart` (`gpui-component-0.12.0/src/chart/`).
- A single series uses `accent.default`; multiple series by provider or type use category colors, no more than 6 series; axes and ticks `Metadata` `text.muted`; grid lines `border.hairline`.
- Value formats and units in [Copy and Formatting · Data Formats](WRITING.md#data-formats); a readable numeric summary must accompany the chart, not just the graphic.
- Expressiveness is E0: no gradient fills, no entrance animation.

## Canvas Interaction

| Item | Rule | Basis |
| --- | --- | --- |
| Selection | Click to select; `Shift` + click adds to or removes from the selection; `Shift` + drag on empty space to marquee; drag on empty space to pan | Marquee already implemented (`library/node-graph/src/interaction.rs:419`) |
| Marquee appearance | 1 px `accent.default` edge + `accent.subtle` background; intersects the marquee to be selected | — |
| Move | Drag nodes; arrow keys move 1 unit, `Shift` + arrow 10 units | — |
| Concurrent AI edits | Moving and arranging rebase layout-only patches onto the latest canvas; nodes the Assistant removed are skipped with a transient in-canvas notice ("The Assistant just changed this canvas; some positions weren't saved."). Other canvas edits that hit a revision conflict reload the latest canvas and show the in-canvas notice "The Assistant just changed this canvas. Your last change wasn't applied." instead of the global error banner. Arranging retries once when the rebased canvas contains nodes the Assistant added; if it still cannot converge, the in-canvas notice offers "Arrange again" (`crates/ui/src/canvas/nodes/semantic.rs`) | — |
| Snap | Off by default (`GraphConfig::snap: None`, `library/node-graph/src/contracts.rs:308-311`); the canvas toolbar offers a "吸附到网格" (Snap to grid) toggle, grid 8 units; holding `Alt` while dragging temporarily inverts | — |
| Alignment guides | While dragging, a 1 px `accent.default` guide appears and snaps within 4 units of an adjacent node's left, center, right, top, middle, or bottom | New; drawn with `paint_quad` |
| Zoom range | 20%–800% (`contracts.rs:309-310`); the zoom bar shows the percentage, and the menu offers 25 / 50 / 100 / 200%, "适应全部" (Fit all), "适应选区" (Fit selection) | — |
| Detail by zoom level | ≥ 50% full card; 25%–50% simplified card; < 25% color block (`canvas/projection.rs:16`, `:422-429`) | — |
| Pan | Left-drag on empty canvas space, `Space` + drag, middle-mouse drag, two-finger scroll; `Shift` + drag marquee-selects instead; the pan cursor is grab | — |
| Minimap | Bottom right 168 × 104 ([Design Spec](DESIGN_SPEC.md#choices-navigation-and-toolbars)), using `node_graph::MiniMap` (`library/node-graph/src/minimap.rs:57`); hides automatically when the whole graph is in the viewport; click to jump | Component exists, canvas panel does not show it yet |
| Connections | Cubic Bézier; `canvas.edge` by default, `canvas.edge_active` on hover and related selection; active connections glow during a run ([Design Language · Motion Patterns](DESIGN_LANGUAGE.md#motion-patterns)) | — |
| Ports | Category color by data type; connectable ports highlight while dragging a connection, non-connectable ports at 35% opacity; snap radius 20 (`connection_radius`, `contracts.rs:313`) | — |
| Node states | Idle, queued, running (status dot pulse 1400 ms, `node_card.rs:27`), success, failed, expired (upstream changed; show `triangle-alert` 12 + Tooltip "输入已变化，需要重新运行" (Input changed; needs to run again) after the title), disabled (50% overall opacity), selected, hovered, connection target | — |
| Add node | Double-click empty space or `Tab`… and other shortcuts, added after the conflict check in [Interaction Guidelines · Keyboard](UX_GUIDELINES.md#keyboard-and-accessibility); the menu has search, grouped by category with category-colored dots | — |
| Copy and paste | `Cmd/Ctrl+C/V`; paste at the pointer position, offset 24 units when the pointer is not over the canvas; `Cmd/Ctrl+D` duplicates | Clipboard payload `ClipboardPayload` (`crates/canvas`) |
| Delete | `Delete` / `Backspace` (`canvas/panel.rs:1626`), executes directly + undo Toast | — |
| Empty canvas | E3 empty state, see [First Run and Empty Projects](#first-run-and-empty-projects) | — |

## Multiple Windows

Openflow has only one main window ([Decided #17](DESIGN_LANGUAGE.md#decided)): a second launch is handed to the running instance by `shell/single_instance.rs`. Dialog, Sheet, and the viewer are all in-window overlays and do not open new system windows; only system file dialogs and system notifications are separate system UI. Window position, size, and fullscreen state persist (`shell/root.rs:667-690`), and on restore, if the original display no longer exists, the window centers on the primary display (`shell/menu_and_window.rs:102-117`).

## Performance Budgets

| Item | Budget |
| --- | --- |
| Frame | ≤ 16.7 ms per frame at 60 Hz; ≤ 8.3 ms during animation on 120 Hz displays |
| Input response | Click or key to visible feedback ≤ 100 ms; typing to character appearing ≤ 16 ms |
| Idle | No new frames are requested when there are no tasks and no animations; Spinner and status dot pulses exist only while tasks run; decorative looping animations stop when the window loses focus |
| Concurrent animation | ≤ 12 elements animating at once on the same screen; grid first reveal staggers at most 8 items (`stagger_max_items`) |
| Animated properties | Only opacity, color, and position/size of small elements; no per-frame relayout of large areas (sidebar collapse uses Kit's clip-width transition) |
| Lists | Virtualize beyond 200 items; at most one screen of new rows per frame while scrolling |
| Canvas | Pan and zoom keep 60 fps with 1000 nodes; thumbnails are not loaded below 25% zoom |
| Images | See [Media Presentation · Performance](MEDIA.md#performance) |
| AI conversations | While streaming, only the last unclosed block is reflowed |

The work counters in `crates/ui/src/perf.rs` (node view model rebuilds, projection runs, conversation row re-measurement, etc.) are used to confirm these budgets in benchmarks; the large-graph benchmark is `library/node-graph/examples/large_graph.rs`.

## Patterns That Do Not Apply

| Pattern | Why it does not apply |
| --- | --- |
| User avatars, profiles | Local single-user app with no accounts |
| Live collaboration cursors, presence | No simultaneous multi-user editing |
| In-app payments, subscriptions | Model costs are settled directly between the user and the provider |
| Touch and mobile layouts | Desktop only |
| Web link preview cards | Does not browse web content |
| Maps | No geographic data; "白模预演" (Previz) is a scene preview, not a map |
| Printing | No printing need |
| Unread red dots, message inbox | No message stream |
| Ratings, likes | No social features |
