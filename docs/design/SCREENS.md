# Openflow Screen Goals

This document lists, per screen, the goals each route and overlay must reach and its expressiveness placement; every item points to the shared component ([Component Interfaces](COMPONENTS.md)) or token ([Design Language](DESIGN_LANGUAGE.md)) that implements it. The rules themselves are owned by [Interaction Guidelines](UX_GUIDELINES.md); this document only states the result on each concrete screen. Screen names match the route and overlay slugs of `ui_snapshot` (`crates/ui/README.md`); acceptance re-screenshots by slug for comparison.

## Page Archetypes and Expressiveness

Each screen's composition archetype is in [Page Layout · Page Archetypes](LAYOUT.md#page-archetypes), and its expressiveness tier in [Design Language · Expressiveness Tiers](DESIGN_LANGUAGE.md#expressiveness-tiers). The "Personality source" column is what makes the screen different from other screens; acceptance checks it with the silhouette test in [Preventing Sameness](DESIGN_LANGUAGE.md#preventing-sameness).

| Screen | Archetype | Tier | Personality source | Expressive elements (≤ cap) |
| --- | --- | --- | --- | --- |
| `home` | A Home | E3 / E2 / E1 | Greeting + input; "继续创作" (Continue creating) equal-width recent-project grid | `Display` greeting, CoverArt recent cards, input focus glow |
| `welcome` | H Wizard | E3 | Left-aligned content column with an uncropped 4:3 studio arch beside it + `Hero` title | Curated studio art, `Hero` |
| `projects` | B Browse | E1 | Uniform cover grid with a filtered count | 0 |
| `assets` | B Browse | E1 | Type count strip (category dots) + media-first grid, switchable equal-height rows | Type count strip |
| `plugins` | B Browse | E1 | Standard header, deliberately plain | 0 |
| `previz` | F Canvas (preview-first) | E2 | Preview image at the selected aspect ratio dominates | Preview image (artwork, not counted), generate button `accent_gradient()` |
| Workspace canvas | F Canvas | E2 | Category-colored nodes, active glow; empty canvas is an E3 empty state | Active glow, generate button; GenerativeArt when empty |
| Workspace documents | E Editor | E1 | Centered reading column | 0 |
| AI assistant | Side panel | E1; empty conversation E3 | Empty conversation brand atmosphere | BrandBackdrop (empty conversation only) |
| Media viewer | G Full-screen media | E2 | Artwork on a neutral background | Generation reveal |
| Settings pages | D Settings / C Detail | E0 | None, as contrast | 0 |

## Global Shell

| Goal | Component / token |
| --- | --- |
| Sidebar selection changes to `state.selected` background + `accent.text`, no longer a large saturated block; nav items and recently opened items align their icon column and text start to the same left edge | NavItem, AppSidebar |
| The sidebar can collapse to a 52-wide icon rail, reachable by shortcut and command palette command, with persisted state | AppSidebar, `layout.rail_width` |
| A section caption is muted `Caption` text aligned with the nav row labels; a later titled group is preceded by `space.section_gap`, and captions hide on the icon rail while rows keep their existing styling | NavSection, AppSidebar |
| Add a circular avatar mark to the bottom workspace row, with the same padding as nav items | NavItem |
| Settings pages and the main interface use the same sidebar component, settings sections have icons, and the top is a "返回" (Back) row | AppSidebar |
| Buttons and menu items no longer show the pointing-hand cursor | Remove `design.rs:296` `clickable` |
| Modifier symbols are unified per platform (macOS `⌘`, others `Ctrl`), never mixed on one screen | Kit `Kbd` |
| The narrow-window threshold is 1100 (`crate::layout::WindowClass`); under Compact the sidebar is an icon rail that overlays the content when expanded | `crate::layout` WindowClass, [Page Layout · Window Sizes](LAYOUT.md#window-sizes) |
| The bottom of the sidebar shows a task entry when background tasks exist, and a mini player when audio is playing | TaskCenterButton, MiniPlayer |
| Concept icons unified: asset library `Images`, plugins `Puzzle`, Previz `Box`; settings sections "文本模型" (Text models) changes to `Cpu`, "媒体模型" (Media models) to `Clapperboard` | ConceptIcon, [Icons and Illustrations · Concepts and Icons](ICONOGRAPHY.md#concepts-and-icons) |
| `F6` / `Shift+F6` cycle focus between regions; selected items in non-focused regions show as inactive selection | [Page Layout · Multi-Panel Focus](LAYOUT.md#multi-panel-focus) |

## Routes

### `home` Home

| Goal | Component / token |
| --- | --- |
| When at least one project is registered, Home paints its page with the solid `AppTheme::home_background()`; the shell panels and the workspace canvas keep their existing surfaces | `AppTheme::home_background()` |
| Greeting area is an E3 hero area: greeting in `Display`, subline `Body` `text.secondary`, no `hero_wash()`; the command palette button is vertically centered with the title line; under Short height the greeting drops to `PageTitle` | HeroHeader |
| The bottom toolbar's attachment, project, and model controls share a height, and "开始创作" (Start creating) matches their height | `size_metrics` |
| The Composer draws one border; focus keeps that border at `border.focus` and adds the composer focus shadow, and a file drag highlights the same border and background through a frameless `DropZone` with no second dashed ring | `composer_focus_shadow()`, `DropZone::frameless()` |
| The four quick-start cards are equal and compact: category-colored icon left of a two-line title and one-line description row, description elided to one line, height from `button_height × 2 + control_gap` (about 72–80 px), all four equal height. The grid uses four equal columns when the measured main column width is at least `layout.reading_width`, otherwise two; under Compact always two, and no card spans two columns. Each card shows a trailing action caption: "填入提示词" (Fill prompt), or "新建项目" (New project) for Blank canvas | Surface Interactive, `category()` colored icons, `container_query` |
| Continue creating sits directly below the Composer and above Quick start in the main column when recent projects exist: recent project cards share equal-width responsive columns sized from the measured main column width, with no fixed column count; under Compact it becomes a horizontally scrolling row whose fade color matches `home_background()` | `recent_grid_columns`, CoverArt, `container_query`, HorizontalScroller |
| The activity column starts with the "开始使用" (Get started) checklist (connect model, create project, first generation), disappearing when all are done or dismissed. Assistant activity is its own bordered, padded panel that hugs its content, like the checklist, with a title and "全部 / 需处理" (All / Needs attention) filter header, inline empty state and actions, and up to five rows for the active filter; under Compact the activity column moves below the main column | Surface, EmptyState Inline, Row, SegmentedControl, [Common Patterns · First Run](PATTERNS.md#first-run-and-empty-projects) |
| Attachments show as AttachmentChip, images with a 56 thumbnail | AttachmentChip |
| When there is no activity yet, use an Inline empty state with actions ("新建项目" (New project), "打开文件夹…" (Open folder…)), not a large blank; when the Needs attention filter has no matches, show its short empty message. Hint cards become ordinary card faces + a 3 px color bar on the left | EmptyState Inline, Surface |
| Blocks stagger in on first paint | First reveal pattern |

### `projects` Projects

| Goal | Component / token |
| --- | --- |
| One header badge shows the total or the filtered count. Search, status, sort and view controls share one filter bar. | CountBadge, FilterBar |
| Every sort uses one responsive grid of equal columns with a 240 px minimum. The first project occupies one slot. | `home/projects.rs` · `uniform_grid_rows`, `grid_columns` |
| The search field has a magnifier and matches the height of the sort selector; status filters sit in the left group of the same tool row | SearchField, `size_metrics` |
| Grid / list switching is an icon SegmentedControl with Tooltips | SegmentedControl |
| Join available metadata with ` · ` and omit missing fields and spare separators. Anchor the `…` menu to its card and keep the trigger visible on the current project. | CoverArt, Surface Interactive, AppMenu |
| List view rows use SimpleTable, 44 high, status column StatusBadge | SimpleTable, StatusBadge |
| Page empty state when there are no projects; Inline empty state + clear filters when filters yield nothing | EmptyState |

### `welcome` Welcome

| Goal | Component / token |
| --- | --- |
| The wizard fills the window without a sidebar. The first step pairs a left-aligned Hero with a rounded 4:3 art card, which shrinks to a smaller side card beside the content in a narrow window. Use Primary for New project… and Outline for Open folder… | HeroHeader, `home/welcome.rs` |
| Subsequent steps: connect a model provider (skippable) → create the first project or open an existing folder; one primary action per step, "跳过" (Skip) as an Outline button at the top right | [Page Layout · Wizard and Onboarding](LAYOUT.md#h-wizard-and-onboarding), Outline `Button` |
| Offer Continue last project as a Ghost action when a recent project exists. | `welcome_actions` |
| The language switch is an Outline dropdown labelled with the current language, uses `Control` size, and shares the top-right toolbar row with `Skip` | Kit `DropdownMenu`, Outline `Button` |

The wizard keeps three steps: Skip advances to the next step and finishes from the last one, Back returns to the previous step, the language change applies immediately, and Continue last project opens the most recent registered project.

### `workspace` Workspace Shell

| Goal | Component / token |
| --- | --- |
| More opens Version history, Trash and Assemble film; the compact layout also folds Share into More. Share and Run stay on the top bar at regular widths; Run labels its scope (`Run selected`, `Run all`, or `Run` with a no-generation tooltip on an empty canvas) and reserves its widest scope label so neighboring actions stay stable. | `workspace/workspace.rs` · `WorkspaceMoreAction` |
| The Home icon button returns to `Home`. The bounded project switcher shows the current project in primary medium text with a trailing chevron and truncates long names when the header is tight; its menu lists recent projects with the active one checked, then `New project…` and `All projects`. | IconButton, SelectTrigger (Ghost), AppMenu |
| Share one 44 px header rail: home, left-panel toggle, and project switcher on the left; inline document tabs and the labeled `All tabs` overflow menu in the middle; borderless save badge, Canvas / Document / Split segmented control, search, More, Share (regular widths), Run, and right-panel toggle on the right. Inspector and Assistant tabs have no underline. | StatusDot, SegmentedControl, Tab |
| Document tabs are the solid rounded variant with close buttons, showing a dot when unsaved; the selected tab stays visible with its full close button, long labels elide before the close button, and whole tabs that do not fit remain in the labeled `All tabs` menu instead of clipping. | `Tabs`, `TabItem` |
| Left panel tabs: Files, Outline, Assets, Skills, Templates, Library. The Library tab remembers its own width; the category filter, pinyin search and the virtualized thumbnail grid share one scroll area, and the quick-create row at the top supports image import. | AppSplit, SearchField, MediaFrame |
| Tasks opens Background tasks from the status bar. Keep save status in the top bar. The status-bar trash button shows a `CountBadge` (hidden at 0, capped at `99+`), toggles the Trash panel, shows the selected state while open, and its tooltip names `Trash` with the platform shortcut (`⌘⇧R` / `Ctrl+Shift+R`). The count loads from `project_trash` on project open and on the debounced `TrashChanged` event. | TaskCenterButton, TaskCenterPopover, CountBadge, IconButton |
| The right panel switches between Inspector and assistant; semantic editing stays docked. At 960×700, opening Inspector collapses the left panel automatically and keeps the main area and the 320-wide Inspector; `Cmd/Ctrl+B` opens the Library as an overlay, which collapses when dragging starts. Version history and trash are separate keyboard-operable entries. | AppSplit, Tab, Diff, [User experience and interaction flow](../architecture/modules/project-model.md#user-experience-and-interaction-flows) |
| The Inspector header leads with `Back` and `Forward` icon buttons (`Cmd/Ctrl+[`, `Cmd/Ctrl+]`) before the kind icon and title; their tooltips name the destination and shortcut. Generation nodes show a `For: <entity>` link to their source entity or variant. | IconButton, link button |
| Title-card generation nodes (`openflow-local` / `title-card`) open with a live preview frame at the node's aspect ratio at the top of the Parameters disclosure: the previous frame stays dimmed with a small spinner while re-rendering, superseded requests are cancelled, and preview errors show localized cause copy with `Open Settings` where FFmpeg/font settings apply and `Retry`. Parameters are grouped as Text (`Text on screen` multi-line field with placeholder `Twenty years earlier`, layout, font size, text color, text style, text fade, font), Picture (`Background image` first-frame slot, fit, look, background color, motion), Timing (duration, fade in, fade out), and Output (ratio, resolution, fps), using full-width segmented controls for layout, motion, look and text style, color swatch previews with hex fields and preset swatches, and `s`-suffixed number fields; the footer action reads `Render` with no cost estimate. Canvas title-card cards show a small `Local` badge and use the preview PNG until an adopted output poster exists. | Inspector title-card layout, `MediaFrame`, `ColorSwatch`, `SegmentedControl`, `NumberField`, `FormSection` |
| The Assemble Film panel gives each clip row a `More actions` menu with `Insert title card after` and a small `+` affordance between rows (keyboard reachable). Inserting creates a default title-card node to the right of the clip on the same canvas, links it after the clip with a re-linked sequence successor, selects it, opens the Inspector with `Text on screen` focused, refreshes the timeline, and is one undoable creation step; failures show a toast. Missing-video rows read `Not rendered yet` with a `Render` button that runs the node. | `Row`, `IconButton`, `AppMenu`, `action_button_sized` |
| Workspace search replaces the center area with a full-panel view whose `PanelHeader` carries the `Workspace search` / `工作区全文搜索` title and close action above the query, replace, result summary and virtualized file-grouped results; Escape and the close action still dismiss the search | PanelHeader, SearchField, CheckboxField, Row |
| When the document editor has focus, `Cmd/Ctrl+B` only bolds and does not toggle the left panel (`workspace/workspace.rs:36` conflicts with `library/rich-text/src/editor.rs:509`) | [Page Layout · Multi-Panel Focus](LAYOUT.md#multi-panel-focus) |

### Canvas (the canvas area in `workspace`)

| Goal | Component / token |
| --- | --- |
| Port diameter changes with zoom: `6 × zoom` clamped to 4–8, default solid `canvas.port` at 90% opacity; on node hover or while dragging a connection it becomes a 9 px hollow highlight | `library/node-graph/src/render.rs` `port_diameter`, `PORT_IDLE_OPACITY` |
| Connections leave output ports horizontally and enter input ports horizontally, with the control point horizontal offset at least 40% of the distance between endpoints, not crossing the card body | `render.rs` `paint_edge` |
| Node card: Node shadow, `radius.md`, 2 px category color top strip, header keeps only the category icon and a medium-weight title; at Full, generation, reference-rail, and Previz cards with an address show one metadata row with the localized type and code ID on the left and status text on the right, Compact keeps only the state text, and Minimal and Glyph show a tooltip-bearing state dot on the icon or preview | `category()`, `crates/ui/src/canvas/nodes/semantic.rs` `semantic_card_element`, `card_meta_row` |
| Selected node 2 px `accent.default` stroke + `accent.glow` outer glow | `accent_glow()` |
| Active connections glow, with one bright dot when a run starts | Active connection pattern |
| Inactive connections use `canvas.edge` at full opacity in both modes; a selection or drag preview dims them to 50%, and high fan-out inactive connections use 50% opacity | [Design Language · Decided](DESIGN_LANGUAGE.md#decided) #4, `library/node-graph/src/render.rs` `INACTIVE_EDGE_OPACITY`, `DIMMED_EDGE_OPACITY`, `library/node-graph/src/element.rs` `HIGH_FANOUT_EDGE_OPACITY` |
| The zoom bar "适配" (Fit) becomes an icon button; the minimap shows at the bottom right (`node_graph::MiniMap`) with `canvas.port` node silhouettes at 55% fill and `border.strong()` strokes, an `accent.subtle` viewport tint at half opacity behind the nodes with a `canvas.edge_active` outline, hiding automatically when the whole graph is visible | FloatingToolbar, IconButton, `library/node-graph/src/minimap.rs` `minimap_node_style`, `minimap_viewport_style`, [Common Patterns · Canvas Interaction](PATTERNS.md#canvas-interaction) |
| The toolbar adds a "吸附到网格" (Snap to grid) toggle; alignment guides show while dragging nodes | [Common Patterns · Canvas Interaction](PATTERNS.md#canvas-interaction) |
| Image nodes display at their original ratio (height 124–293, Contain), video nodes show the cover frame, duration, and hover preview, audio nodes show the waveform; the node delete button icon changes to `Trash` | MediaFrame, Waveform, ConceptIcon |
| Image, video, and audio generation cards show a compact `GenerationFrame` while queued or generating (`16:9` for image and video, `16:5` for audio) and for adopted image results with `Contain` framing at the card aspect clamped between portrait `3:4` and landscape `16:9`; adopted video results show a `Contain` poster frame with play and duration badges. A glow-tier celebration plays when a result the user is viewing completes; particle tier for the first project and first generation | GenerationFrame, Celebration |
| Empty canvas is an E3 empty state: generated graphic, "从一句话开始" (Start with a sentence) input, three starter templates | EmptyState `.art()`, GenerativeArt |
| Arrange canvas (`Alt+Shift+F`) arranges the whole canvas or a multi-card selection. Smart arrangement keeps the generic left-to-right flow when the arranged set has no video generation card; otherwise video generation cards form a top-to-bottom spine ordered by `Sequence` and first/last-frame chains with scene blocks ordered by current vertical position, exclusive inputs stack left by depth, shared assets group by role in a far-left lane near their users' median row with sub-columns when tall, downstream cards sit right, unconnected cards grid below by role and title, video-free connected groups use the flow layout below the spine, the spine top-left stays anchored, and snap grid applies | `crates/canvas/src/layout.rs` `compute_shot_spine` |
| Thumbnail decoding takes the size step from display size × scale factor, replacing the fixed 160 step | MediaFrame, [Media Presentation · Sizes](MEDIA.md#sizes) |
| Run status shows on the generation card. The RunBar shows multi-node impact, cost and the optional pause after each layer; cards preview candidate takes, missing targets and recycle deadlines. Dragging a Library entity or document onto the canvas creates a generation node with a layout entry, dragging a connection selects the structural role, and B2 can create the entity and its generation node together. | MultiStateButton, Popover, MediaFrame |

### Documents (the document area in `workspace`)

| Goal | Component / token |
| --- | --- |
| Keep the filename in the tab. The compact toolbar shows Save only for a loaded, dirty document without a conflict. | `document/panel.rs` · `toolbar_height`, `save_visible` |
| Center the reading column with `layout.editor_padding_y` above and below. Mount the mention picker at the caret and edit existing references in place from their chips. | ReferenceDetails, [Page Layout · Editor](LAYOUT.md#e-editor) |
| The external modification notice becomes an InlineAlert (Warning) at the top of the document area with "重新载入" (Reload) | InlineAlert |
| The semantic document Chip gets completion, hover, jump and diagnostics from the same snapshot. Clicking a Chip or pressing Enter on it opens the anchored reference picker for variant, media and selector changes. Conflicts keep the local and disk versions for comparison, and resolving validates the current revision. | Chip, ReferenceDetails, InlineAlert, Diff |
| Canvas ↔ document split switching uses content swap | Content swap pattern |

### `assets` Asset Library

| Goal | Component / token |
| --- | --- |
| The folder panel aligns its bottom edge with the content area; the panel is 216 wide (`home/assets.rs:40`), title `Eyebrow`, rows use Row; hidden when the content area width < 900 | Row, PageScaffold `Browse` |
| The type strip owns type filtering. Show one result count alongside it. Group search and sort below with view and density controls. | FilterBar, `home/assets.rs` |
| Three grid densities (120 / 180 / 260); text below the image, not over the asset; non-image types show type icons (video `Film`, audio `AudioLines`) | MediaGrid, MediaCard, ConceptIcon |
| The details column is 300 wide, resizable 260–420, appearing as an overlay when the content area < 1100; metadata uses MediaInfo, and generated assets show provenance | AppSplit, OverlayPanel, MediaInfo |
| The grid fills the remaining height and accepts drops over its entire area. Grid, rows and list share thumbnail rendering. | `DropZone::frameless()`, MediaFrame |
| The cache entry cap is computed from the byte budget, no longer fixed at 64 | `ThumbnailCache`, [Media Presentation · Performance](MEDIA.md#performance) |
| The empty asset library uses a Page empty state, with the button "打开示例素材" (Open sample assets) or an Outline import (the header already has a Primary import); the drop hint goes into the empty-state description | EmptyState Page |
| Asset card hover strengthens the stroke, the type badge uses category colors; the selection frame is drawn outside the image, with no selection tint overlay | MediaCard, `category()` |
| Thumbnail and viewer decoding apply EXIF orientation; the viewer no longer re-encodes through PNG | MediaFrame |

### `plugins` Plugins

| Goal | Component / token |
| --- | --- |
| Remove the hard-coded 402-high empty box; when the environment lacks plugin support, show an InlineAlert Info explaining the reason and the Connectors alternative | InlineAlert, PageScaffold |
| Keep the standard header and regular grid (minimum card width 280), with no feature row: the plugins page is the plain page among E1, contrasting with projects and assets | PageScaffold `Wide` |
| Installed plugins sort by display name, then id; each card shows the badge, id and version, an enable switch and Configure when the plugin has a settings page | Surface, StatusBadge, SwitchField |
| Install names the package, id, first 16 digest characters with a copy action, and every canonical permission with its origins before any write; upgrade and digest-change warnings sit above the permission list | AppDialog, Field, InlineAlert |
| Uninstall and permanent local-data deletion are separate destructive confirmations; permanent deletion is reachable only through the uninstall dialog's leading action | AppDialog Destructive, DialogActions |
| Legacy JavaScript entries form a read-only group with an Incompatible badge and a migration-guide action | SectionHeader, StatusBadge, InlineAlert |

### `previz` Previz

| Goal | Component / token |
| --- | --- |
| Preview-first: the preview image of the selected aspect ratio is contained and centered, dominating the page, with the form in a 720 column below the preview; the generate button uses `accent_gradient()` | [Page Layout · Canvas](LAYOUT.md#f-canvas), MediaFrame |
| Field labels and placeholders are separate: label "场景描述" (Scene description), placeholder gives an example | Field |
| Ratio and duration use SegmentedControl with a clear selection | SegmentedControl |
| The page has a clear primary action; when the editor is unavailable the primary action is disabled and explained in a Tooltip and InlineAlert | InlineAlert, Kit `Button` |

### Assistant (the AI sidebar in `workspace`)

| Goal | Component / token |
| --- | --- |
| Empty conversation uses brand atmosphere + a compact brand artwork beside the title + 3 lightweight suggestion rows in one quiet group that insert into the Composer on click or Enter/Space | BrandBackdrop, Surface Inset, Row |
| The header stays visible on an empty conversation and uses one `PanelHeader` with optional back navigation, a truncating session title with a full-title Tooltip and a nonshrinking trailing group for `New chat` (`Cmd/Ctrl+Shift+N`), `Conversation history` and the conversation menu; the title renames in place from the menu beside the same trailing group | PanelHeader, IconButton, Tooltip, AppMenu |
| Keep automatic context in the pending tray. With defaults alone Send stays disabled and Outline. Real input makes it Primary. Show Stop during a run. | `agent/composer.rs` · `send_button_style` |
| Theme Markdown and display resolved `@{…}` references as names. Preserve literal addresses in code spans and blocks. Reveal Copy on hover. | `agent/transcript.rs` · `readable_references`, IconButton |
| Run stages use segmented progress; tool call cards expand; copying messages and code blocks uses icon confirmation | StageProgress, Disclosure, IconButton `.confirming()` |
| Cards unify as Surface Inset, no longer each setting its own border | Surface |
| Thinking is a three-dot pulse, stopping when the window loses focus; after completion the thinking card collapses to "思考了 12 s" (Thought for 12 s) | Loading and thinking pattern, [Common Patterns · AI Conversations](PATTERNS.md#ai-conversations) |
| Auto-follow stops after the user scrolls up and a "跳到最新" (Jump to latest) appears; rate-limit errors show a countdown that becomes "重试" (Retry) when it reaches zero | [Common Patterns · AI Conversations](PATTERNS.md#ai-conversations) |
| Images in messages display at their original ratio within 320 × 240, clicking opens MediaViewer; resolved references use readable names | MediaFrame, MediaViewer |
| Approval and structured question cards dock in one scroll column above the composer; each card names the object and consequence, keeps secondary actions quiet and the single primary action distinct on the right, and preserves explicit consent, refusal, skip, required-field validation, multi-step, custom responses, shortcuts, patch paths and diffs, command directory and sandbox details, and external destinations; selecting an option never submits or approves | Surface, OptionCard, ScrollRegion, StatusBadge |
| Conversation history replaces the transcript as a full panel with one `PanelHeader` (back navigation, the short `History` / `历史` heading with the full `Conversation history` / `会话历史` tooltip and a `New chat` trailing action), search plus a virtualized list grouped by Today, Yesterday, Last 7 days and Older; each row shows the title on the identity line with Running, Readonly or Current status badges, relative time and message count on the second line (full timestamp on hover), and an Open, Rename, Fork and Delete menu shown on hover or keyboard highlight | PanelHeader, SearchField, Row, StatusBadge, AppMenu, AppDialog Destructive |

### Settings

All settings pages: PageScaffold `Reading`; cards are Surface Card + SectionHeader; immediate settings are SettingRow; text field groups are Field + FormActions; at most one Primary per screen; destructive actions in the "危险区" (Danger zone). Settings are E0 surfaces: no gradients, generated graphics, `Display` sizes, or celebration; empty states use icons only.


| Route | Goal | Component / token |
| --- | --- | --- |
| `settings-general` | Group everyday settings under Preferences and canvas controls under Canvas. | Surface, SettingRow |
| `settings-text-models` | The card header has only one Primary (add provider); selecting a provider chip and using the labeled **Edit provider…** and **Add model** actions next to the chips edits the provider or adds a model; the table shares one font size, first column 500; empty values `—`; after selecting a row, details appear below the table in one two-column grid with content swap | SimpleTable, content swap |
| `settings-media-models` | Header "Add provider" is the only Primary action. Provider and type filters merge into one row: type is SegmentedControl, provider is Select. Status column StatusBadge shows Ready, Needs configuration, Source disabled, Schema unavailable or Unavailable; sources without model rows keep a provider row with their status. Details use one two-column grid showing the source badge with the plugin ID beside it, exact provider/model IDs, status with missing fields and the balance explanation, the balance, and the WAV-only note for audio. | SegmentedControl, StatusBadge, SimpleTable, InlineAlert |
| `settings-media-add-provider` | Form AppDialog Large over Media models: a single-select choice list with a leading radio-check indicator and always-visible prompt, `{plugin_name} · {version}` and model count per row; loading caption, InlineAlert error with Retry, and an inline empty state whose "Open plugin settings" closes the dialog before navigating; `Add` is the only Primary action. | AppDialog, Row, InlineAlert, EmptyState |
| `settings-appearance` | Let ChoiceCards fill their rows. System previews light and dark together. Theme default clears the accent override. The custom swatch previews the editable hex value. Fit Display and motion within the column at 1280 px window width. | ChoiceCard, ThemePreview, ColorSwatch |
| `settings-personalization` | Use an Inline empty state instead of placeholder text when memory is empty; "删除本地记忆" (Delete local memory) is DangerOutline in the danger zone, disabled when there is no memory; the two cards' button positions and semantics match | EmptyState, FormActions |
| `settings-connectors` | Only the header "添加连接器" (Add connector) is Primary; the MCP empty card uses an Inline empty state with an add entry; the A2A card lists imported teams with online/offline status and enable/disconnect actions, and its empty state makes no connect promise until the host exposes an A2A connect command; the web search summary becomes a labeled Field read-only value (provider display name, unit); the browser path has a "选择…" (Choose…) button | EmptyState, Field, FormActions |
| `settings-plugins` | Installed rows mirror the home cards; Configure opens the plugin's declarative settings page in place with a back action to the list; media tools stay as "Not available yet" rows; when plugins are unavailable, show an InlineAlert instead of linking home | SettingRow, InlineAlert, PageScaffold |
| `settings-developer` | Keep only the single confirmation in the page card, no longer popping a dialog with the same content; the confirmation card has a Warning icon | InlineAlert Warning |
| `settings-developer-unlocked` | The prompt text area shows the built-in prompt as a read-only reference or placeholder; "保存" (Save) is enabled only when modified | Field, FormActions |
| `settings-logs` / `settings-logs-seeded` | The page header and filter region stay fixed while the table fills the remaining height and owns the only vertical scroll with a sticky header; the table sits directly on the card face, no bordered container; timestamps `Metadata`; level column StatusBadge; the expand chevron is at the row start, and the detail area is indented to the second column with `surface.sunken` and a 2 px left vertical line; empty states name the active filters and offer Clear filters | Kit `DataTable` projection, StatusBadge, Disclosure |
| `settings-about` | The brand card uses the brand atmosphere; when no update source is configured, "检查更新" (Check for updates) is disabled and explained in a Tooltip; the repository row shows the address on the right; the data directory path uses `Code` font; "在访达中显示" (Show in Finder) switches copy by platform | BrandBackdrop, Kit `Button`, `TypographyRole::Code` |

## Overlays

| slug | Goal | Component / token |
| --- | --- | --- |
| `command-palette` | Clip the overlay to its rounded corners. Use `Search projects and commands…` / `搜索项目和命令…`, default-size rows, spacing between groups and trailing shortcut keycaps. Group footer hints by `↑↓`, `↵` and `Esc`. | Surface Overlay, `shell/command_palette.rs` · `shortcut_keycap` |
| `quick-open` | Same as above; opens in Files mode with an empty query, a mode-specific placeholder and a read-only mode badge above the field; file rows show the relative path on the right in monospace `Code` (`text.muted`, single-line elided); the panel height follows content when there are few results | Same as above |
| `canvas-add-node-menu` | Opens from the toolbar `Add node`, `Tab`, or a canvas double-click; `Media` submenu with image/video/audio nodes and `Import media file…` and the Image/Video/Text/Audio generation entries; every top-level row keeps the icon column aligned; no search field | Surface Floating, `floating_shadow()`, AppMenu |
| `canvas-context-menu` | Right-clicking the empty canvas opens the canvas context menu at the pointer: `Add node` submenu, `Paste` / `Select All` / `Undo` / `Redo` disabled when unavailable, `Fit view` / `Reset zoom` / `Snap to grid`, and `Arrange canvas`; every top-level row has an icon and shortcut hints appear where bindings exist | AppMenu, `floating_shadow()` |
| `canvas-node-context-menu` | "从画布移除" (Remove from canvas) and "复制地址" (Copy address); the menu does not cover the node title | AppMenu |
| `workspace-file-tree-context-menu` | All items have icons; rename and delete show shortcuts | AppMenu |
| `workspace-tab-context-menu` | No icon column reserved when there are no icons; add close and reopen shortcuts; disabled contrast matches `text.muted` | AppMenu |
| `hover-primary-button` | Hover is `accent.hover`, cursor is the arrow | Kit `Button` projection |
| `new-project` | Form AppDialog Medium; footer unified DialogActions; disabled "创建" (Create) uses the Kit disabled style with a reason Tooltip; path row same height; placeholder gives an example | AppDialog, Field |
| `projects-rename` | Form AppDialog Small; unified top-edge position; name stem preselected | AppDialog |
| `projects-delete` | Destructive AppDialog Small; checkbox unchecked by default; checked state, both consequence hints and the project folder path are visible without scrolling; Cancel keeps the project | AppDialog Destructive, Checkbox |
| `workspace-file-rename` | Same as above, title `ModalTitle` 16; input has a focus ring; file name stem preselected | AppDialog |
| `workspace-file-delete-confirm` | Destructive AppDialog: danger icon, title `删除"画布1.json"？` (Delete "canvas1.json"?), one sentence on consequences (whether the disk file is deleted, whether recoverable), button "删除文件" (Delete file) | AppDialog Destructive |
| `settings-add-connector` | Form AppDialog Large; all top labels; parameters and environment variables are Textarea; "导入 MCP JSON" (Import MCP JSON) goes into a collapsed-by-default group; test connection failure uses input rejection feedback | Field, FormSection, input rejection pattern |
| `settings-text-provider-editor` | Footer left "删除供应商" (Delete provider) is DangerOutline, right "取消 / 保存" (Cancel / Save); "获取模型" (Fetch models) is a multi-state button next to the model field; API key description goes below the field | DialogActions, MultiStateButton, Field |
| `settings-text-model-editor` | Reasoning and protocol use SegmentedControl or Select with a clear selection; empty numeric fields show the "继承" (Inherit) placeholder and one shared token-limit hint below the row | SegmentedControl, Field |
| `settings-media-configure` | Title "Configure {provider}" on one line with no second, larger provider title; per-rule editors for input, number with bounds, switch and select; required markers and defaults; the secret field appears only when the provider needs one and shows "Leave empty to keep the stored key." when a key is saved; local validation sets field errors and a rejected save keeps the dialog open with an InlineAlert; the details pane clears a stored key through its own destructive confirmation. | AppDialog Form Large, Field, InlineAlert |
| `settings-media-cost-reminder` | Unified field spacing and top labels; checkbox focus ring does not overflow the dialog padding; amounts have a currency prefix | Field, inset focus ring rule |
| `settings-logs-export` | Labels baseline-aligned with controls (top labels); dialog edges clear in dark mode; export is a multi-state button + segmented progress | Field, `floating_shadow()`, MultiStateButton, StageProgress |
| `workspace-version-history` | The overlay owns the only static title and content has one layer of padding. Use two-line checkpoints with a HEAD badge, change summary pills, inline warnings and an Affected files panel. Place Restore project after the changes and diff. | OverlayPanel, Row, InlineAlert |
| `workspace-trash` | Keep `OverlayPanel` placement, title, padding, Escape and focus rules. The header shows the `N items · 12.3 MB` summary and the line `Items are deleted automatically after their countdown`. The toolbar has `All` / `Candidates` / `Media` / `Other` segments with counts, a select-all checkbox, and `Restore N` + `Delete permanently` when a selection exists or `Empty trash` (danger ghost) otherwise. Content is a responsive virtualized thumbnail grid grouped by `Today` / `Yesterday` / `Earlier`: `TrashCard` thumbnails for images, video posters with duration, audio waveform or icon tiles, and concept icon tiles with extensions; candidate titles use `<node display name> · #<index>` with file-name fallback, captions use reason · `Cleans in N days` (`Cleans soon` when expired, warning color on the final day). Cards show an accent selection ring + check badge, an arrow cursor, and a hover/focus overlay with `Restore` + `More actions` (`Preview`, `Delete permanently`). Click selects, `Cmd/Ctrl`-click toggles, `Shift`-click ranges, `Cmd/Ctrl+A` selects the filter, arrows move focus, `Space` previews, `Enter` restores, `Delete`/`Backspace` confirms permanent deletion, and double-click opens the viewer. Restore shows per-outcome toasts (candidate restore to node with `Show`, orphaned candidate restore to `Assets (media/outputs/…)`, localized failure); batches show one summary toast. Destructive confirmations name count and total size and state `This can’t be undone`; Cancel does nothing. Loading uses a skeleton grid, empty uses a concept-icon Page `EmptyState`, filter no-match offers `Show all`, and errors offer `Retry`. Disabled actions explain busy reasons in tooltips; the grid owns the only scroll. | OverlayPanel, TrashCard, SegmentedControl, CheckboxField, EmptyState, InlineAlert, Toast, AppDialog |
| Creative Studio | One shell and header identify the active drawer. Use readable shot references in the cut, selectable matrix rows with a fixed footer showing selection count, cost and dispatch, and per-shot dialogue timing for audio-first work. | `workspace/creative_studio.rs`, OverlayPanel |
| Template preview | Use one overlay title and a localized built-in name where available. Hide location and refresh for built-ins. | TemplatePreviewPanel, OverlayPanel |
| `media-viewer` | Keep playback transport over the media, details in the info column and comparison controls in `media-viewer-compare`. | MediaViewer, CompareView |
| `task-center` | A floating shadow separates the panel from the workspace. Keep the header fixed while the bounded task list scrolls. | TaskCenterPopover, [Long Tasks and Queues](PATTERNS.md#long-tasks-and-queues) |
| **NEW** `plugin-permission` | Permission confirmation names the package, id, version and digest, lists every granted permission with origins, and keeps the first 16 digest characters in Code with a copy action | AppDialog Form, Field, InlineAlert, IconButton |
| **NEW** `plugin-uninstall` | Destructive confirmation names the plugin, states that configuration, credentials and project content are kept, and separates "Delete local data…" from the primary uninstall | AppDialog Destructive, DialogActions |
| **NEW** `plugin-delete-data` | Second destructive confirmation lists exactly the retained local data that will be removed and the project content that stays | AppDialog Destructive |
| **NEW** `plugin-action-permission` | Node-action confirmation names the action and node and lists every outbound destination before the plugin reads the node | AppDialog Confirm, Field, TypographyRole::Code |
| **NEW** `canvas-plugin-node-menu` | The node menu appends a "Plugin actions" submenu with the permitted actions for the active node type; the semantic menu keeps remove and copy address above it | AppMenu, AppMenuItem |
| Toast (all) | Surface Floating + tone color bar on the left; motion from tokens; auto-dismiss varies by tone | Toast |
