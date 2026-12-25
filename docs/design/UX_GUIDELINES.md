# Openflow Interaction Guidelines

This document specifies which component to use in which scenario, plus the rules for overlays, notifications, forms, navigation, lists, interaction states, empty/loading/error states, keyboard and accessibility, and lists where each motion pattern is used. Visual tokens and motion parameters are in [Design Language](DESIGN_LANGUAGE.md), control measurements in [Design Spec](DESIGN_SPEC.md), and component interfaces in [Component Interfaces](COMPONENTS.md). Component names in this document refer to the shared components in [Component Interfaces](COMPONENTS.md) or to gpui-kit components. Page composition and splits are in [Page Layout](LAYOUT.md), media in [Media Presentation](MEDIA.md), patterns such as search, multi-select, drag and drop, long tasks, and AI in [Common Patterns](PATTERNS.md), copy in [Copy and Formatting](WRITING.md), and icons in [Icons and Illustrations](ICONOGRAPHY.md); scenario lookup is in [the design documentation index](README.md).

## Component Selection

### Feedback and Overlays: Choose the Lightest Surface That Works

Ordered from lightest to heaviest by "degree of interruption". Start at the top of the table and find the first component that meets the need.

| Need | Component | Don't use for | Openflow example |
| --- | --- | --- | --- |
| Explain an icon, show a shortcut or a disabled reason | Tooltip | Repeating text already on the button; interactive content | Canvas toolbar icons, disabled "检查更新" (Check for updates) explaining the reason |
| Field format or value error | Error text below the field (Field's `error`) | Dialogs, Toast | Connector "启动命令" (Launch command) empty; amount is not a number |
| A persistent, noticeable but non-blocking condition in an area | InlineAlert (in-page banner) at the top of the affected area | Ordinary descriptions; empty-state decoration | Failed to fetch the model list (D10); document changed externally on disk; plugin management unavailable in this build |
| An async result that needs no decision | Toast | Success already visible in the UI; the only outlet for critical errors | Asset added to canvas (C9), diagnostics bundle exported (D8), delete node with "撤销" (Undo) |
| A long task that completes while the app is not in front | System notification (Kit `Notification::system`) | Results visible in the foreground | Background video generation completes |
| A few controls bound to an object without interrupting the task | Popover | Multi-step flows, main flows | Quick node property editing, color picking, `@` mentions |
| A visible entry to a set of executable commands | DropdownMenu | Only one command | Project card "…", document actions, AI history |
| Commands for the object under the pointer | ContextMenu | The only entry to a command (there must also be a menu, button, or shortcut) | Canvas empty space, nodes, connections, file tree, tabs |
| Execute a command or jump from anywhere | Command palette | Form input | `Cmd/Ctrl+K` global commands, `Cmd/Ctrl+P` quick open |
| A short task the user must focus on (one screen, one submit) | Dialog | Information display; configuration longer than one screen | New project (A4), rename, add connector, edit provider |
| A confirmation with severe, non-undoable consequences | AlertDialog | Undoable operations | Overwrite the disk version (C8), save conflict (C3), delete a canvas file on disk, delete local memory |
| An undoable destructive operation | Execute directly + Toast with "撤销" (Undo); hold to confirm for bulk or high-cost cases | Non-undoable operations | Delete node, delete conversation, remove an asset from the library |
| Longer supporting work done while watching the main object | Sheet (right side) | Simple operations; covering the necessary part of the main object | AI history, plugin details, asset details |
| Page-level different tasks | Route (page) | Temporary tasks | Settings, projects, asset library |

Rules:

- **Titles state the specific question**: `删除"画布1.json"？` (Delete "canvas1.json"?) instead of `确定吗？` (Are you sure?). The AlertDialog body states the consequence in one sentence (whether it is recoverable, whether the disk file is deleted), and buttons state the action itself (`删除文件` (Delete file)), not `确定` (OK).
- **Success does not show a dialog**: success uses a Toast, inline status, or icon confirmation.
- **Recurring warnings** offer a "不再提示" (Don't show again) checkbox and persist it.
- **Do not stack modals**: at most one AlertDialog on top of a Dialog (for example, discard unsaved changes). Do not open a second Dialog inside a Dialog; to start a second task, close the current Dialog first or use content swap.
- **When the page already carries a confirmation in a card, do not pop up a dialog with the same content again** (developer options keep only the confirmation in the page card).

### Selection Controls

| Need | Component |
| --- | --- |
| Binary setting that takes effect immediately | Switch |
| Binary option inside a form that takes effect on submit; multi-select | Checkbox |
| 2–4 mutually exclusive options, short, all need to be visible | SegmentedControl |
| 2–5 mutually exclusive options that need explanation | RadioGroup |
| More than 5 or dynamic mutually exclusive options | Select; Combobox when searchable |
| Visual options (palette, style, accent color) | ChoiceCard (selectable card with preview) or ColorSwatch |
| Continuous values | Slider with the value shown beside it; NumberInput for precise input |
| View switching (grid / list) | SegmentedControl icon variant with Tooltip |
| Switching sibling content within a page | Underline Tabs |
| Open documents | Document tabs (solid rounded variant) |

Pointer-interactive controls use `Size::Medium` (the default) or `Size::Small` in dense shell and panel rows; never `Size::XSmall` or `.xsmall()`. `XSmall` is reserved for inline `Kbd`, `Tag`, count/rolling badges, and icons inside tags, enforced by `style_hygiene::xsmall_control`. Form fields use the shared `InputField`, `TextareaField`, `SelectField`, `SelectTrigger`, and `NumberField` controls, and booleans use `CheckboxField` and `SwitchField`: the whole checkbox label/indicator row and switch label/description row is one clickable hit area, the checkbox indicator is 16 px at Medium (14 px Small) with a minimum 32/28 high hit row (square 32/28 when unlabeled), and the switch track is 36×20 Medium (28×16 Small) inside a 32/28 minimum row with Space toggling and the focus ring on the track or label-free row. SelectTrigger rotates its trailing chevron while open; SelectField owns its field frame but keeps a static chevron because `SelectState` exposes no open state.

## Overlay Layers and Scrims

Layers from bottom to top:

| Layer | Contents | Scrim | Dismissal |
| --- | --- | --- | --- |
| 1 Page | Content, fixed header, fixed table header | — | — |
| 2 In-page floating | Canvas toolbar, zoom bar, minimap, drag preview | — | — |
| 3 Popup | DropdownMenu, ContextMenu, Popover, Select dropdown, add-node panel | None | Esc, click outside, execute a command |
| 4 Notification | Toast | None | Auto or close button |
| 5 Non-blocking centered | Command palette, quick open | `surface.scrim_soft` | Esc, click the scrim, execute a command |
| 6 Sheet | Right-side Sheet | `surface.scrim_soft`; no scrim when non-blocking | Esc, close button, click the scrim |
| 7 Modal | Dialog, AlertDialog | `surface.scrim` | Esc, cancel; clicking the scrim only closes an **unmodified** non-destructive Dialog |
| 8 Hint | Tooltip | None | Pointer leaves, Esc |

Rules:

- All overlays open through Kit `Root` (`crates/ui/AGENTS.md` "Bootstrap, `Root`, and overlays"); Esc closes the topmost layer and returns focus to the trigger.
- The command palette and quick open attach to the window root layer, horizontally centered on the **window**, with the top edge at 12% of viewport height, width `min(560, window width − 2 × overlay_edge_margin)`, and `scrim_soft` underneath.
- Dialog and AlertDialog use the same vertical position: the top edge sits at 15% of viewport height, minimum 48 (`Dialog::margin_top`, `gpui-component-0.12.0/src/dialog/dialog.rs:535`); when content exceeds the viewport, Kit clamps it within the margins (`dialog.rs:709-720`), the body scrolls, and the title and actions stay fixed.
- Dialog width takes only the three steps `layout.dialog_sm/md/lg` (360 / 440 / 560); the actual width is `min(step, viewport width − 2 × overlay_edge_margin)`.
- Leave 4 px between a popover and its trigger; a mouse-triggered ContextMenu opens from the pointer position and flips at window edges; when the menu should not cover the name of the object it acts on, prefer opening downward, then to the right.
- Popovers do not stack, except submenus.

## Notifications, Banners, and Status

| Channel | When | Rule |
| --- | --- | --- |
| Field error | A single field is invalid | Below the field, `status.danger` text + stroke; no Toast |
| InlineAlert | Persistent region-level condition | At the top of the affected area, before the content; tone Info / Warning / Danger / Success; disappears automatically when the condition clears; only non-critical conditions can be dismissed manually; at most one action button (`重试` (Retry), `重新载入` (Reload)) |
| Toast | Async result | Bottom right of the window, above the status bar, at most 3 at once, newest at the bottom; one line of message + at most one action; Info / Success disappear after 5 s, timing pauses on hover; Error with an action does not auto-dismiss, without an action 8 s; repeated Toasts from the same source merge by `id1` instead of stacking |
| Status bar / inline status | Persistent, low-importance state | Save status, node count, zoom percentage; the same information appears in only one place |
| System notification | Long task completed while the app is in the background | Sent only when the app is not in the foreground; clicking returns to the corresponding project |

The same event goes through only one channel. Error text first states the localized "what happened and how to recover", with `external_message` below as secondary quoted text (`crates/ui/AGENTS.md` "Error and stage localization").

## Forms

### Layout

| Rule | Content |
| --- | --- |
| Columns | Forms are always single-column. Only semantically paired short fields sit side by side: width / height, min / max, max results / timeout, split evenly with FieldRow. Two unrelated long fields never sit side by side. |
| Label position | Top labels by default: the label is 6 px above the control, description and error are 4 px below. "Immediate setting rows" on settings pages use a left-right layout: label + description on the left, control on the right (Switch, Select, SegmentedControl). The 84 px fixed left label column is no longer used. |
| Grouping | Fields are grouped semantically, group titles use `SectionTitle`; 12 between fields, 20 between groups. Forms with more than 8 fields must be grouped; optional advanced fields go into a collapsed-by-default "高级" (Advanced) group. |
| Field width | Name, path, key, URL, multiline text: fill the column. Select: natural width, minimum 200, maximum 320. Numbers: 120 (with a unit suffix). Path row: the path input fills elastically with `min_w_0()`, the "选择…" (Choose…) button keeps its natural width, and wraps to the next row when narrow. |
| Multiline | Values explicitly needing multiple lines (parameters, environment variables, prompts) use Textarea, at least 3 lines, never a single-line input. |
| Placeholder text | An example value or format (`例如 npx -y @modelcontextprotocol/server` (for example npx -y @modelcontextprotocol/server)), not repeating the label. Empty optional numbers show "继承" (Inherit) or a unit hint. |
| Field controls | Text inputs, textareas, number fields, selects, and menu triggers use the shared `InputField`, `TextareaField`, `NumberField`, `SelectField`, and `SelectTrigger` at `size_metrics(size).input_height` (32 Medium / 28 Small), `input_padding_x` 10, `radius.md`, `surface.sunken`, and a 1 px resting `border_control()` stroke in both styles; hover becomes `border_strong()`, focus uses a 2 px inset `border.focus` ring, invalid uses a 1 px `status.danger` stroke with `Field` error text, and disabled uses `state_layer(surface.sunken, Hover)` background with `text.muted` and no stroke. `SelectTrigger::variant(SelectTriggerVariant::Ghost)` drops the field frame for title-bar and toolbar triggers: button-height text-only geometry, `state.hover` / `state.pressed` background, and `state.selected` with `text.primary` while open. Select menus open from `SelectTrigger` (rotating chevron) or `SelectField` (static chevron limitation). |
| Read-only values | Display with `Body` or Code text, not a disabled input. `InputField::read_only` and `read_only_value` render static non-focusable `Role::Label` text skipped by Tab order; empty values show `—`. |
| Width cap | Page forms stay within the `layout.reading_width` 720 column; dialog forms fill the dialog's inner width. |

### Validation Timing

1. No errors while typing.
2. Validate format after the field loses focus; once a field already shows an error, switch to validating as you type, and clear the error immediately when the input becomes valid.
3. On submit, validate all fields, show all errors at once, and move focus to the first invalid field; keep everything the user typed.
4. Validations that need the network (test connection, fetch models) are triggered by an explicit button, with results shown next to the button or below the field.
5. The primary action stays clickable when "invalid"; clicking it shows all errors. It is disabled only when "unmodified" or "submitting". Single-field dialogs (rename) disable the primary action when the field is empty and explain why with a Tooltip.

### Saving and Applying

| Scenario | Model |
| --- | --- |
| Immediate settings such as Switch, Select, SegmentedControl, Slider | Take effect immediately, no save button; on failure roll back the control and show an inline error |
| Text field groups in settings cards | Explicit save: `还原` (Revert, Ghost) + `保存` (Save, Primary) at the bottom right of the card; enabled only after changes; when unmodified, `保存` is disabled rather than hidden, and stays in place |
| Dialog forms | `创建` (Create) / `保存` (Save) submits; `取消` (Cancel) discards; when modified, Esc or clicking the scrim first confirms "放弃更改？" (Discard changes?) |
| Submitting | The primary action enters the multi-state button's "running" state; other fields stay editable but no longer submit; on completion close the dialog or show an inline result |

A screen has only one solid primary button: when several cards on a settings page each have Save, only the Save on the modified card is Primary; the others are disabled.

### Destructive Actions

- Dialog footer: dangerous actions go on the **left**, styled `DangerOutline`; `取消` (Cancel) and the primary action are on the right, with the primary action farthest right. Dangerous actions never appear in the middle of the footer.
- Destructive actions on settings pages are collected into a "危险区" (Danger zone) group at the bottom of the page or card, with `DangerOutline` buttons. Only the confirmation button in an AlertDialog uses solid `Danger`.
- When there is nothing deletable, the delete button is disabled (for example, local memory is empty).
- Confirmation copy states the object and scope: `删除 3 个节点` (Delete 3 nodes), `删除"Night Courier"的本地记忆` (Delete local memory for "Night Courier"). Do not offer "全部批准" (Approve all) (`crates/ui/AGENTS.md` "Explicit destructive confirmation").

### Dialog Structure

| Region | Rule |
| --- | --- |
| Title area | Title `ModalTitle` 16/22 600, plain text (Kit derives the accessible name from the `.title()` text); optional subtitle `Body` `text.secondary` for the object name or consequence; for destructive confirmations, a 32 px `status.danger_surface` circular icon container sits left of the title. No two-line titles. |
| Body | Padding `dialog.body_padding` 16 in both styles; `space.section_gap` between fields; `Field` supplies the 6 px label gap and 4 px detail gap |
| Footer | Unified DialogActions: background `surface.sunken`, top edge `border.subtle`, padding `dialog.footer_padding_y` 12 × `dialog.footer_padding_x` 16, buttons and actions `dialog.action_gap` 8 apart, right-aligned; the left may hold one secondary or dangerous action |
| AlertDialog | Uniform `dialog.alert_padding` 20 and block gap `dialog.alert_gap` 14, `border.default`, plain right-aligned actions without the footer band |

## Navigation and Sidebars

### Global Sidebar

- Structure: brand row (Logo + name + collapse button) → search entry (opens the command palette) → main navigation → `最近打开` (Recently opened) group → bottom workspace row. Settings pages use the **same** sidebar component, with main navigation replaced by settings sections and a "返回" (Back) row at the top.
- Group captions and spacing: group titles use muted `Caption` text aligned with the row labels through the shared `RowProfile::label_inset` (`padding_x + icon_size + gap`), not with the row icon. A titled group that follows another visible group gets `space.section_gap` above its caption; the first group, untitled groups and the icon rail add no extra gap, and no divider is drawn. The caption stays `space.control_gap` above its rows and uses the Caption line height rather than a full navigation row so the group header stays compact.
- Nav item NavItem: height 30 (Precision) / 34 (Tactile), icon 16 + text `Navigation` 13/20, left/right padding 10, radius `radius.md`. Selected: `state.selected` background + `accent.text` text and icon + weight 500; hover `state.hover`; keyboard focus a 2 px inset focus ring (the sidebar clips outer rings).
- Nav items and "Recently opened" items share the same left edge: icon column 16 wide, status dot centered within the icon column.
- Counts (project count) use `Metadata`, right-aligned.

### Collapsing and Expanding

| Item | Rule |
| --- | --- |
| Form | Expanded `layout.sidebar_width` 232; collapsed into a `layout.rail_width` 52 icon rail, showing icons only with names in Tooltips; `最近打开` (Recently opened) is hidden in the icon rail |
| Trigger | The collapse button in the brand row; shortcut macOS `Cmd+\`, other platforms `Ctrl+\`; command palette command "切换侧栏" (Toggle sidebar) |
| Motion | Kit `Sidebar`'s `collapsible` icon mode, 200 ms `ease_in_out_cubic` clip-width transition (built into Kit, `gpui-component-0.12.0/src/sidebar/mod.rs:30`), content laid out directly at the target width without per-frame reflow; text disappears with the clip instead of moving separately |
| Reduced motion | Immediate (`EffectTransition` via `with_animation`, `gpui-base-0.12.0/src/animation.rs:221-231`) |
| Memory | Collapsed state and dragged width persist to the UI preference |
| Narrow window | When the window width < 1100, collapse to the icon rail by default; when the user expands it, it overlays the content and collapses when clicking outside |
| Drag to resize | During dragging only the preview width updates, with one commit on release; double-clicking the divider restores the default width |

The workspace left file panel and the AI sidebar follow the same collapse rules: left panel `Cmd/Ctrl+B`, AI sidebar `Cmd/Ctrl+J` (`crates/ui/src/workspace/workspace.rs:36-37`); width ranges, yield order, and persistence are in [Page Layout · Splits](LAYOUT.md#splits).

### Tabs and Top Bar

- Workspace top bar: one 44 px rail holds the `Back to Home` icon button, the left-sidebar toggle, and the project switcher `SelectTrigger` in the `Ghost` variant on the left, the inline document tabs in the middle, and the borderless save badge, Canvas / Document / Split segmented control, search, `More`, `Share` (folded into `More` under Compact), Run, and right-panel toggle on the right. The switcher uses a bounded width with `min_w_0` truncation, `text.primary` at medium weight with a subtle trailing chevron, and the arrow cursor (never link styling); it yields width to the inline tabs on narrow or scaled-text headers so the active tab and its full close button, the `All tabs` menu, and right actions stay reachable. Its menu lists recent projects with the active project checked, then `New project…` and `All projects`. Run names its scope in its visible action text (`Run selected` / `Run all`; a canvas without generation nodes keeps `Run` with a no-generation tooltip), reserves its widest scope label so neighboring actions stay put, and unavailable states explain why in the tooltip.
- Document tabs: solid rounded variant ([Design Spec · Choices, Navigation, and Toolbars](DESIGN_SPEC.md#choices-navigation-and-toolbars)) at the Medium 32 px height with explicit 14 px labels, sitting inline in the workspace header; a canvas tab is labeled with the canvas name (`main`, not `canvas.json`), a document tab with its file name, and the tooltip shows the full path plus the unsaved state. Each tab reserves a slot for its close button, which is visible on the selected tab and appears on hover elsewhere; an unsaved dot takes that slot until the tab is hovered. The selected tab stays visible with its full close control; its label elides before the close button, and whole tabs that do not fit move into the labeled `All tabs` menu at the end of the tab area, never an unlabeled caret or clipped tab.

## Lists, Tables, and Cards

| Form | When | Rule |
| --- | --- | --- |
| List | Single main attribute, scannable items (file tree, search results, recent projects, menus) | Row height from the `list_row_height` Size row; interactive rows at least 22; stable left icon column and right trailing action column |
| Table | Comparing multiple attributes (models, logs, MCP servers) | Row height from `table_row_height`; fixed header, `surface.sunken`, `Caption` `text.secondary`; numbers, times, and IDs use `Metadata`; the status column uses StatusBadge; empty values `—`; first column weight 500 |
| Card grid | Visual objects (projects, assets) | Minimum card width 240 (projects) / assets by density 120 / 180 / 260 ([Media Presentation · Views and Density](MEDIA.md#views-and-density)), columns = floor((available width + gap) / (minimum width + gap)), column widths equal; when there are fewer projects than columns keep the column width without stretching; gap 16 |

Rules:

- Home Quick start is not a card grid; its explicit four/two-column layout is [Page Layout · A Home](LAYOUT.md#a-home).
- Row separators inside a surface use `border.hairline`, with no outer frame added; tables inside cards do not get a bordered container.
- When a table row is expandable: chevron at the row start, the expanded area indented to the second column's start, background `surface.sunken`, with a 2 px `border.default` vertical line on the left.
- Collections over 200 rows use a virtual list (`uniform_list` or Kit `DataTable`), with selection kept by domain ID, not index.
- Keep the project card `…` trigger visible on the current card and anchor the menu to it. Selected rows retain their trailing actions. Provide another route to commands revealed only on hover.
- Density: both styles default to `Size::Medium`; use `Size::Small` only in dense shell or the panel positions that call for it, and do not mix two row heights on the same page.

## Interaction States

State priority: disabled > pressed > hover > default; selected is a persistent state that stacks with the previous four; keyboard focus is drawn independently and visible together with hover and selection. Hover and pressed overlays are immediate discrete styles; changes to selection, switch, and enabled states transition per `motion.normal` (see [Design Language · Feasibility Boundaries](DESIGN_LANGUAGE.md#gpui-feasibility-boundaries)), except sidebar navigation selection, which switches immediately. Cursor rules are in [Design Language · Cursors](DESIGN_LANGUAGE.md#cursors).

| Component family | Hover | Pressed | Keyboard focus | Selected / Open | Disabled | Loading |
| --- | --- | --- | --- | --- | --- | --- |
| Primary button | `accent.hover` | `accent_pressed()`; Tactile drops the Control shadow | Outset 2 px focus ring, with a 2 px surface-color gap between ring and fill | — | Kit disabled style (15% background, `muted_foreground` text at 50%), no additional overall opacity; Tooltip explains the reason | Multi-state button's "running" state |
| Outline / Default button | `raised` + `state.hover` | `raised` + `state.pressed`; drop the Control shadow | Outset focus ring | — | Same as above | Same as above |
| Ghost / icon button | `state.hover` | `state.pressed` | Outset focus ring | Tool toggles: `state.selected` + `accent.text` | Same as above | Icon replaced with a Spinner |
| Danger / DangerOutline | Base + `state.hover` | Base + `state.pressed` | Outset focus ring | — | Same as above | — |
| Input, Select, Textarea | Resting 1 px `border_control()` in both styles; hover stroke becomes `border.strong()` | — | 2 px `border.focus` stroke (replacing the original stroke, no outset) | SelectTrigger chevron flips when open; SelectField chevron stays static | `state_layer(surface.sunken, Hover)` background, `text.muted` text, no stroke | Spinner at the tail |
| List row, nav item, table row | `state.hover` | `state.pressed` | 2 px inset focus ring | `state.selected` + `accent.text` (navigation, tree) or background only (table) | `text.muted`, no hover | — |
| Interactive card | Stroke `border.strong` + `Elevation::Node`; the hidden "…" appears | `state.pressed` overlay, shadow removed | Outset focus ring, radius +2 | 2 px `accent.default` stroke | Does not appear | Shimmer on the cover |
| SegmentedControl | Unselected item `state.hover` | `state.pressed` | Outset focus ring on the selected item | `surface.raised` tinted by `state.selected` + Control shadow + `text.primary` 500; indicator slides | Entire control Kit-disabled | — |
| Underline Tab | `text.primary` | — | Inset focus ring | 2 px `accent.default` underline + 500 | `text.muted` | — |
| Menu item | `state.hover` | `state.pressed` | Keyboard highlight matches hover | Check mark | `text.muted`, no hover | — |
| Switch / Checkbox / Radio | Checkbox indicator hover stroke `border.strong()`; Switch off track uses `border_control()` fill and stroke; whole CheckboxField/SwitchField label row is clickable | — | Outset focus ring around the indicator row or switch track (row when label-free) | On state `accent.default`; thumb and check use `spring_control`; checkbox indicator 16/14, switch track 36×20/28×16 | Shared fields use `disabled_opacity()` once; hit row minimum height 32/28 | — |
| Canvas node | Stroke `border.strong`, ports enlarge and appear | — | 2 px `border.focus` | 2 px `accent.default` stroke + `accent.glow` outer glow | — | Spinner 12 at the right of the header |
| Canvas port | 9 px hollow highlight, `canvas.edge_active` stroke | — | — | While dragging a connection, connectable ports `accent.default`, non-connectable ports 35% opacity | — | — |
| Canvas connection | 2 px, `canvas.edge_active` | — | — | Active: `accent.glow` glow | — | — |

Focus rings are uniform: width `focus_ring_width()` 2 px, color `border.focus`; where an outset is possible, extend 2 px outward (radius +2); where a container clips (sidebar, table, menu, scrolling list), use an inset ring instead. Focus rings appear only during keyboard navigation (`focus_visible`, `gpui-pre-0.3.15/src/elements/div.rs:1342`).

## Empty, Loading, Error, and Success

| State | Rule | Component |
| --- | --- | --- |
| Empty for the first time | State what will appear here + one next action. Page-level: a 32 px icon in a 64 px `accent.subtle` circle, title `SectionTitle`, description `Body` up to two lines, one button; when the header already has a primary button with the same name, the empty-state button uses Outline or becomes a complementary action (such as "打开示例项目" (Open sample project)). Container height is decided by the parent, with content at 40% from the top of the available area | EmptyState Page |
| Empty within a region | One line of description + an optional text-link action; does not fill the whole sidebar height, leaving room for content below | EmptyState Inline |
| Search / filter with no results | State the current conditions and offer "清除筛选" (Clear filters); distinguish from "there is no data" | EmptyState Inline + clear button |
| Feature unavailable | State the reason and an alternative path; do not link to another page that is equally unavailable | InlineAlert Info |
| Loading < 300 ms | Do not show a loading indicator | — |
| Loading, shape known | Skeleton (Kit `Skeleton`), only on first load | Skeleton |
| Loading, shape unknown or partial | Spinner 16, placed where the content will appear | Spinner |
| Long task | Segmented progress + current stage name + cancel | StageProgress |
| Error (region) | What happened + how to recover + `重试` (Retry); keep already-loaded content | InlineAlert Danger |
| Error (field) | Below the field | Field `error` |
| Success | No extra notice when the result is visible; icon confirmation or Toast when the result is invisible | IconConfirm / Toast |

## Keyboard and Accessibility

- Every pointer-reachable action has a keyboard path. Tab moves between controls; arrow keys move within lists, tables, trees, and menus; ←/→ expand and collapse tree nodes.
- Primary commands use `Cmd` (macOS) / `Ctrl` (other) + letter; shortcuts appear at the end of menu items and in Tooltips, using Kit `Kbd` with the modifier symbols of the current platform; do not mix `⌘` and `Ctrl` on the same screen.
- Menu items show the registered shortcut for the command; fill in missing bindings for common commands: duplicate node `Cmd/Ctrl+D`, rename `F2`, delete `Delete`, close tab `Cmd/Ctrl+W`, reopen tab `Cmd/Ctrl+Shift+T`. Before adding a binding, check for conflicts with existing bindings and text editing shortcuts.
- In a Dialog, Enter activates the focused control; from a single-line field, or from a control that does not use Enter, it triggers the primary action. Esc equals cancel. On open, focus enters the first field; a dialog without fields focuses the primary action, except destructive and discard dialogs, which focus Cancel so a stray Enter never deletes or discards. Focus returns to the trigger after close.
- Icon buttons must have an accessible name; state must not be conveyed by color alone, and a status dot must have text or a Tooltip beside it. Broken or invalid references keep the `CircleAlert` icon, `status.danger` text and an invalid accessible label/tooltip in both editors and chips.
- Text contrast: body text ≥ 4.5:1, `text.muted` only for supporting text (theme contrast tests live in `library/theme/src/contrast.rs`).
- Respect the system reduce motion setting, see [Design Language · Reduced Motion](DESIGN_LANGUAGE.md#reduced-motion).
- All visible text is localized (`t!(...)`); accessible names may stay in English (`crates/AGENTS.md` component design rule 5).

## Motion Placement

Motion is limited to the placements below and the [expressiveness tier](DESIGN_LANGUAGE.md#expressiveness-tiers) of the region. Timing and easing follow the [Motion Patterns](DESIGN_LANGUAGE.md#motion-patterns). Start transitions on a state change, keep input available, and resume interrupted transitions from the current sample. Request animation frames only while active in a focused window.

| Pattern | Where used | Tier ceiling | Reduced Motion |
| --- | --- | --- | --- |
| Overlay enter/exit | Dialog and AlertDialog (FadeSlide) | E0 | Show and hide immediately |
| Status color transition | List selection, switch tracks, primary buttons becoming enabled, save status dot | E1 | Show the final color immediately |
| Sliding indicator | SegmentedControl (grid / list, all / needs attention, ratio, duration, language, Files / Outline / Assets / Skills), Settings Underline Tabs | E0 | Position switches immediately |
| Content swap | Provider configuration dialog changing from configuring to configured, and asset preview switching between image and video | E0 dialog, E2 preview | `motion.fast` cross-fade, height and position immediate |
| Route Content Swap | Main content only for Home, Projects, Assets and Plugins, and for entering or leaving Workspace or Settings. Also applies to Settings model list ↔ detail and Workspace canvas ↔ document split. Sidebars and top bar stay fixed. | E0 Settings, E1 shell and split | Fade capped at `motion.fast`, no offset |
| Expand / collapse | Log row details, Agent tool call cards and form Advanced group. In the file tree only the folder chevron rotates. Child rows are shown and hidden immediately. | E0 logs and forms, E1 tool calls and file tree | Rotation and height immediate. Any fade is capped at `motion.fast`. |
| Shared element | Canvas node and asset card thumbnail ↔ MediaViewer, and Agent tool call row ↔ details | E2 MediaViewer, E1 tool calls | `motion.fast` cross-fade, bounds immediate |
| Right-side Sheet | AI conversation history, plugin details and asset details | E1 | Show and hide immediately |
| Rolling Number | Odometer for ZoomBar zoom, RunBar progress and estimated cost. PopIn for CountBadge on project and asset counts and the TaskCenter trigger in the status bar. | E0 controls and status bar, E1 browse counts | Show the final formatted number immediately |
| Multi-state button | Canvas RunBar, AI Composer send, diagnostics bundle export and provider model fetch | E0 | Show the final width and state immediately |
| Segmented progress | Agent run stages (`StageCode`), diagnostics bundle export and provider model fetch | E0 | Update to the reported progress immediately |
| Hold to confirm | Delete multiple selected nodes, delete conversation and remove assets from the library, with an Undo Toast | E0 | Keep the hold duration and show progress as text |
| Icon confirmation | `IconButton::confirming()` for copy message, Prompt, code or path, and successful export or relink | E0 | Swap icons immediately and retain the confirmation dwell |
| Text State Swap | Workspace save badge and RunBar stage label | E0 | Replace the label immediately |
| First reveal | Home greeting, Composer, Quick Start and Continue Creating on first paint. On Projects, Assets and Plugins, stagger only the first eight visible items on first load or top-level category changes. Live search results update immediately. | E3 Home, E1 browse | Show all content immediately |
| Viewport Focus | Canvas Fit View, Reset 100%, minimap jump, reference-to-definition jump and diagnostic node location. Highlight the target node once after arrival. | E2 | Jump immediately and mark the target without a pulse |
| Container height | AI Composer growing or shrinking as lines wrap, and the error row of an individual form field | E1 Composer, E0 form | Height immediate. Any error text fade is capped at `motion.fast`. |
| Message entrance | Newly appended AI conversation messages. History loads, conversation switches and streamed updates to an existing message appear directly. | E1 | Show the message immediately |
| Tactile icon press | Emphasized primary icon actions in Tactile style | E0 | Remove the control shadow immediately and keep the original icon size |
| Input Rejection Shake | Rejected provider key validation, failed MCP connector test and rejected rename with invalid characters | E0 | Show the field error with no shake |
| Loading and thinking | AI thinking, node estimating, model list fetching | E2 node, E1 AI, E0 model list | Static icon and text |
| Active connection | Canvas connections during a run and connections to the selected node | E2 | Keep the static glow and omit the travelling dot |
| Generation reveal (Clip Reveal) | A visible generated image or video becomes ready | E2 | `motion.fast` cross-fade with the final clip and no glow |
| Compare slider reset | MediaViewer comparison reset and 0%, 50% and 100% split presets. Dragging follows the pointer immediately. | E2 | Set the split position immediately |
| Mini Player Presence | Background audio mini player in the shell | E0 | Show and hide immediately |
| Waveform playhead | Audio waveform during playback. Seeking updates the playhead immediately. | E2 | Show each reported or sought position immediately |

Command palette, quick open, menus, Popover, @ Mention and keyboard navigation are outside the motion whitelist. Keep their input and selection feedback immediate.

`TooltipGroup` and animated Toast stack gap closing depend on upstream `gpui-kit` support. Both are deferred until that support lands.

Excluded patterns are fullscreen curtain or mosaic transitions, scroll-driven parallax, origin-aware Popover or dropdown transitions, boundary damping and flick-to-dismiss, blur-masked cross-fades, 3D tilt, cursor spotlights, magnetic controls and pronounced bounce, and interface sound effects, mobile gestures and fullscreen confetti.
