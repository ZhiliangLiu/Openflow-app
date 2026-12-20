# Openflow Page Layout

This document specifies window size classes, the region breakdown of the app shell, the templates for the eight page archetypes, content width and grid, spacing in each region, header structure, toolbars, splits, scrolling and sticky elements, the conditions for breaking the default grid, and the focus rules between multiple panels. Visual tokens are in [Design Language](DESIGN_LANGUAGE.md), component interfaces in [Component Interfaces](COMPONENTS.md), and scenario-based lookup in [the design documentation index](README.md).

Sizes are GPUI logical px. Precision / Tactile value pairs are written `a / b`. Tokens marked **NEW** live in `style.layout`; placement is in [Component Interfaces · New Theme Tokens](COMPONENTS.md#new-theme-tokens).

## Window Sizes

### Width Classes

The class is determined by the window content area width (`window.viewport_size()`) and recomputed when the window size changes.

| Class | Window width | Global sidebar | Page left/right padding | Workspace side panels | Home activity column |
| --- | --- | --- | --- | --- | --- |
| Compact | < 1100 | Collapses to a 52 icon rail by default; when expanded it overlays the content | **NEW** `layout.page_padding_x_compact` 32 | Both side panels are not shown at once: opening one collapses the other | Moves below the main column as a full-width block |
| Regular | 1100–1599 | Expanded 232 | `layout.page_padding_x` 48 | Can show both | Right side 300 |
| Wide | 1600–2399 | Expanded 232 | 48 | Can show both, default width | Right side 300 |
| Ultra | ≥ 2400 | Expanded 232 | 48, content column centered | Can show both, default width | Right side 300, centered together with the main column |

- The narrow-window threshold is 1100 (`crate::layout::WindowClass`), above the 960 minimum window width, so Compact automatically collapses the sidebar to the 52 icon rail, consistent with [Interaction Guidelines · Collapsing and Expanding](UX_GUIDELINES.md#collapsing-and-expanding).
- A sidebar collapsed automatically while the window is Compact expands automatically when the window returns to Regular; a sidebar the user collapsed manually does not expand automatically as the window grows wider.

### Height Classes

| Class | Window height | Rule |
| --- | --- | --- |
| Short | < 760 | Page top padding drops to **NEW** `layout.page_padding_top_compact` 24 (home 32); the home greeting drops from `Display` to `PageTitle`; Dialog top edge sits at `max(layout.page_padding_top 48, 15% of viewport height)` with bottom margin `layout.overlay_edge_margin` 24, the body scrolls, and the header and footer stay fixed; media viewer hides the bottom filmstrip |
| Regular | ≥ 760 | Defaults |

### Minimum Size

The minimum window is 960 × 700 ([Decided #12](DESIGN_LANGUAGE.md#decided); implemented in `crates/ui/src/ui.rs` and `shell/menu_and_window.rs`). At 960 × 700 all of the following must hold at the same time:

- Workspace main area width ≥ 420 (`crates/ui/src/workspace/workspace.rs:47`), left panel 232 visible, AI sidebar collapsed automatically.
- The 720 settings reading column displays fully with the 52 icon rail + 32 padding (52 + 32 + 720 + 32 = 836 < 960).
- Asset page grid at least 3 columns, folder column hidden, details column appears as an overlay.
- No Dialog exceeds the viewport: at 700 high the top edge is `max(48, 15% × 700)` = 105, the bottom margin is `overlay_edge_margin` 24, and the body scrolls when content is taller than the remaining height; `dialog_lg` 560 + 2 × 24 margin < 960.

### Responsive Approach

- Window-level classes (sidebar, padding, activity column position) read the window size.
- Region-level layout (grid column count, whether a form inside a panel wraps) uses `container_query` (`gpui-pre-0.3.15/src/elements/container_query.rs:33`) based on the region's actual size, not "window width minus an estimated sidebar width" computed in the view. Existing counterexample: the assets page estimates content width with `PAGE_SIDE_INSET` 328 (`crates/ui/src/home/assets.rs:39`, `:428-437`), which becomes wrong as soon as the sidebar width changes.

## Shell Regions

```
┌────────────────────────────── System title bar (native) ───────────────────────────────┐
│ Global sidebar │ Header (home, browse, detail, settings) / workspace top bar 44        │
│ 232 / 52       │   (project switcher · inline tabs · save · modes · actions · toggles)  │
│                ├────────────────┬────────────────────────────────────┬─────────────────┤
│                │ Left panel 232 │ Main area (≥ 420)                  │ Right panel 400 │
│                │ 180–420        │                                    │ 320–640         │
│                ├────────────────┴────────────────────────────────────┴─────────────────┤
│                │ Status bar 24 (workspace only)                                        │
└────────────────┴───────────────────────────────────────────────────────────────────────┘
```

| Region | Appears in | Size | Surface | Rule |
| --- | --- | --- | --- | --- |
| System title bar | All | Platform native | Platform native | Title is fixed to "Openflow" (`ui.rs:124-126`); do not draw a custom title bar or put controls in the title bar |
| Global sidebar | Home, projects, assets, plugins, Previz (`Route::shows_home_sidebar`, `root.rs` test `home_sidebar_is_hidden_in_workspace_and_settings`) | 232, collapsed 52, drag 180–320 | L1 `surface.panel` | Structure in [Interaction Guidelines · Global Sidebar](UX_GUIDELINES.md#global-sidebar) |
| Settings sidebar | Settings | 232, collapsed 52 under Compact | L1 | Same AppSidebar component as the global sidebar, with a Back row at the top |
| Header | Non-workspace routes | Height follows content | Same background as the page | Structure in [Header Structure](#header-structure) |
| Workspace top bar | Workspace | 44 (`layout.workspace_top_bar_height`) | L1 | Home button, left-sidebar toggle, and project switcher on the left; inline document tabs using the tab-strip metrics (minimum 36 `layout.workspace_tab_strip_height`, padding 8, gap 4) with the labeled `All tabs` overflow menu in the middle; the selected tab stays visible with its full close button while long labels elide, and whole tabs that do not fit remain in the menu. Borderless save status, Canvas / Document / Split segmented control, search, More, Share, Run, and the right-sidebar toggle sit as Medium 32 controls on the right. Share folds into More under Compact; Run labels its scope (`Run selected` / `Run all`; an empty canvas keeps `Run` with a no-generation tooltip) and reserves its widest scope label so neighboring actions stay stable. |
| Left panel | Workspace | 232, 180–420 (`workspace.rs:41-43`) | L1 | Tabs: Files, Outline, Assets, Skills, Templates, Library; only whole tabs that fit stay visible and the rest remain in the labeled More menu. The file tree uses Small 28 toolbar controls: the search field shrinks with `min_w_0` beside four icon buttons, and the template tab stacks its search+refresh row above a full-width kind SegmentedControl at 180–232 px so nothing clips. The Library tab remembers its own width: default 280, range 220–420 |
| Main area | Workspace | Fills, ≥ 420 | Canvas `surface.canvas`; document reading column on `surface.canvas` | Hosts the canvas or the document; split evenly when split |
| Right panel | Workspace | 400, 320–640 (`workspace.rs:44-46`) | L1 | Inspector / Assistant tabs without underlines |
| Status bar | Workspace | 24 (`layout.workspace_status_bar_height`) | L1, top edge `border.subtle` | Only global status: running task count, background task entry, connection status; the compact task trigger is fixed at 24 high with a 16 px icon; no editable controls; separator ` · ` |

Between panels: Precision separates with 1 px `border.subtle` and `panel_gap` 0; Tactile uses `panel_gap` 8 and `panel_inset` 8 to make panels floating blocks (`library/theme/src/style.rs:43-45`, `:99-101`).

## Page Archetypes

Each route belongs to one archetype. The archetype decides composition, width, and protagonist; expressiveness tiers are in [Design Language · Expressiveness Tiers](DESIGN_LANGUAGE.md#expressiveness-tiers).

| Archetype | Route / screen | Protagonist | Expressiveness |
| --- | --- | --- | --- |
| A Home | `home` | Greeting + input | E3 greeting area, E2 input area, E1 the rest |
| B Browse | `projects`, `assets`, `plugins` | Work images | E1 |
| C Detail | Model details, provider details, plugin details in settings | The object itself | E0 |
| D Settings | `settings/*` | Form | E0 |
| E Editor | Workspace document area | Body text | E1 |
| F Canvas | Workspace canvas area, Previz | Artwork | E2 |
| G Full-screen media viewer | Asset preview, generation result viewing | Media | E2 |
| H Wizard / onboarding | `welcome`, new project, first run | Current step | E3 first step; E0 form content on later steps |

### A Home

```
│ page_padding_top_hero 56                                                                          │
│ ┌ main column ≤ 1080 ─────────────────────────────────────┐ gap 32 ┌ activity column 300 ────┐    │
│ │ Greeting area (Display)                                 │        │ Get started checklist    │    │
│ │ Composer input (≥ 120 high)                             │        │ Task queue               │    │
│ │ Quick start: 4 equal cards (2 when narrow)              │        │ Assistant activity panel │    │
│ │ Continue creating: recent project large cover + small   │        │                          │    │
│ │ small cards                                             │        │                          │    │
│ └─────────────────────────────────────────────────────────┘        └─────────────────────────┘    │
```

- Section spacing `layout.section_gap` 28; 16 between the greeting area and the input.
- A populated Home paints its page with `AppTheme::home_background()`; the shell and the workspace canvas keep their surfaces. The greeting does not use `hero_wash()`; the command palette button sits in the greeting row, centered on the title line.
- Quick start uses four equal icon cards when the measured main column width is at least `layout.reading_width`, otherwise two equal columns; under Compact it always uses two. No card spans two columns.
- Continue creating sits below Quick start in the main column and uses a different composition: a cover-led feature row ([Preventing Sameness](DESIGN_LANGUAGE.md#preventing-sameness) rule 3).
- Assistant activity is one bordered, padded panel that hugs its content, like the checklist. Under Compact the activity column moves after the main column, and Continue creating becomes a horizontal scroller whose fade color is `home_background()`.

### B Browse

```
│ Header: title + count                                                    [secondary] [primary action]     │
│ Description (optional)                                                                                    │
│ Filter bar (fixed): [search] [type segmented] [sort]                             [view] [density]         │
│ ┌───────────────────────┐   ┌ grid / list (virtualized) ──────────────────────┐   ┌─────────────────────┐ │
│ │ Folder column 216     │   │ Uniform project cards or asset thumbnails       │   │ Details column 300  │ │
│ │ (assets only)         │   │ Fill the available height                       │   │ (when selected)     │ │
│ └───────────────────────┘   └─────────────────────────────────────────────────┘   └─────────────────────┘ │
```

- Content max width **NEW** `layout.browse_max_width` 1440, centered at Wide and above.
- The assets type strip uses Medium 32 `FilterChip`s in a wrapping flex row; at 960 the chips wrap onto a second row inside the header instead of overflowing or truncating. The folder column shows when the content area width ≥ 900 (`home/assets.rs:442-444`); the details column shows as a split when there is a selection and the content area width ≥ 1100, and at narrower widths appears as a right-side overlay (`Elevation::Panel`, dismissed with Esc or by clicking empty grid space).
- Grid and list rules are in [Interaction Guidelines · Lists, Tables, and Cards](UX_GUIDELINES.md#lists-tables-and-cards) and [Media Presentation · Views and Density](MEDIA.md#views-and-density).

### C Detail

```
│ ← Back  Model list                                                                         │
│ [icon 40] Name (PageTitle)  StatusBadge                    [secondary] [primary]           │
│ One-line description                                                                       │
│ ┌ body 720 ───────────────────────────┐           ┌ metadata column 280 (Wide+) ────────┐  │
│ │ FormSection …                       │           │ DescriptionList                     │  │
│ └─────────────────────────────────────┘           └─────────────────────────────────────┘  │
```

- Back row `Control` 13, `text.secondary`, icon `ChevronLeft` 14; 12 from the title.
- At Regular and below, the metadata column folds into a FormSection at the end of the body.
- Switching from "list → detail" uses [content swap](DESIGN_LANGUAGE.md#motion-patterns).

### D Settings

- Settings sidebar + reading column `layout.reading_width` 720; `PageScaffold` with `PageWidth::Reading` keeps the reading column left-aligned to the content area's left padding, not centered (forming a stable left edge with the sidebar); `Wide` and `Browse` keep centered columns.
- One FormSection per section; section spacing `section_gap` 28.
- Form pages with explicit saving fix FormActions at the bottom (height 56, top edge `border.subtle`, background `surface.canvas`); settings that apply immediately have no save button ([Interaction Guidelines · Saving and Applying](UX_GUIDELINES.md#saving-and-applying)).

### E Editor

- Fix the compact toolbar above the centered `reading_width` column. Compute its height with `document/panel.rs` · `toolbar_height` and inset the editor vertically by `layout.editor_padding_y`.
- Wide content (tables, images, code blocks) may break out to 960 while staying centered; tables wider than 960 scroll horizontally inside their block.
- The outline lives in the Outline tab of the left panel, not in a separate column beside the body.

### F Canvas

- The canvas fills the main area with no padding. Floating toolbars sit `layout.canvas_edge_margin` 12 / 16 from the main area edges.
- Fixed positions: FloatingToolbar top left, ZoomBar bottom left (`min_width` `layout.zoom_bar_min_width` 166, height `layout.floating_toolbar_height` 44), minimap bottom right (168 × 104), selection action bar appears 8 above the selection, empty-canvas hint centered.
- Floating elements do not overlap: the bottom-left ZoomBar occupies `floating_toolbar_height` and the selection action bar bottom offset is `canvas_edge_margin + floating_toolbar_height + canvas_edge_margin`, leaving 12 / 16 between the zoom bar top and the action bar above it; the bottom-right minimap and zoom stack stay clear of both.
- Previz: the preview image takes priority, contained and centered in the available area at the selected aspect ratio (16:9, 9:16, 2.39:1, 1.85:1, 4:3, `home/home.rs:1406`), with controls on one row below the image.

### G Full-Screen Media Viewer

```
│ Top bar 48: file name · 3 / 24              [compare] [info] [show in Finder] [close]  │
│                                                                                        │
│                     Media (Contain, centered, neutral background)                      │
│  ‹                                                                                  ›  │
│                                                                                        │
│ Filmstrip 72 (Wide and above, hidden under Short)                  Info column 300 (I) │
```

- Covers the entire window content area (above the global sidebar), with a neutral media background ([Media Presentation · Background and Color](MEDIA.md#background-transparency-and-color)).
- The top bar and filmstrip fade out after the pointer is still for 2 s (`motion.normal`) and fade in when the pointer moves or a keyboard action occurs; under reduced motion they show and hide immediately.
- Interaction details are in [Media Presentation · Preview and Viewer](MEDIA.md#preview-and-viewer).

### H Wizard and Onboarding

```
│  [step indicator 1 — 2 — 3]                     [Language ▾] [Skip]                    │
│             ┌ content column 560 ───────────────────────────────────┐                  │
│             │  Title (Hero on the first step, then PageTitle)       │                  │
│             │  Description                                          │                  │
│             │  This step's content                                  │                  │
│             └───────────────────────────────────────────────────────┘                  │
│ Footer (fixed): [Back]                                                                 │
```

- Content column is capped at `layout.dialog_lg` 560 on the first step and `layout.reading_width` 720 on later steps. The first step centers the content column and artwork as a group; later steps are left-aligned at the page inset. The first step centers vertically in the body; later steps start at `page_padding_top` (24 under Short). The step toolbar pads its top and bottom by `space.panel_padding`.
- Welcome occupies the window without a sidebar. Pair the first step with a rounded 4:3 art card. Under Compact the artwork shrinks to a smaller side card beside the content. Later steps place the form below a banner.
- Each step has exactly one primary action inside the content; `Back` sits in the fixed footer, `Skip` is an Outline button at the top right, and the Welcome step's language dropdown is an Outline control showing the current language. Step count ≤ 4.
- When the new project is presented as a Dialog `dialog_md`, it also follows "one primary action per step".

## Content Width and Grid

| Token | Value | Used for |
| --- | ---: | --- |
| `layout.reading_width` | 720 | Settings, forms, document body, detail body, Previz control area |
| `layout.wide_width` | 1080 | Home main column, plugins page |
| **NEW** `layout.browse_max_width` | 1440 | Grid of the projects and assets browse pages |
| `layout.dialog_sm` / `md` / `lg` | 360 / 440 / 560 | Dialogs and wizards |
| `layout.editor_padding_y` / `layout.inspector_padding` | 40 / 16 | Editor top and bottom / Inspector content |
| `layout.field_group_gap` | 20 | Gap between field groups in reference details |
| `layout.popover_width` | 320 | Caret picker and reference details |
| `layout.creative_studio_width` / `layout.template_preview_width` | 460 / 380 | Creative Studio and template overlays |
| **NEW** `layout.grid_columns` | 12 | Asymmetric splits inside wide columns |
| **NEW** `layout.grid_gutter` | 24 (Compact 16) | Gutter of the 12-column grid |

- The 12-column grid is used only for page-level asymmetric composition: detail page 8 + 4, home feature area 7 + 5, generation result 8 + 4. Implemented with `grid_cols(12)` and `col_span` (`gpui-pre-0.3.15/src/styled.rs:752`, `:836`).
- Card grids do not follow the 12 columns; they fill automatically by minimum card width: columns = floor((available width + gap) / (minimum card width + gap)), column widths equal, and when there are fewer projects than columns keep the column width without stretching. Minimum card widths: projects 240, plugins 280, assets by density ([Media Presentation · Views and Density](MEDIA.md#views-and-density)). Quick start uses the explicit four/two equal grid in [A Home](#a-home), not the auto-fill rule.
- Text line width does not exceed 720; at any class, body text does not get longer as the window widens.

## Region Spacing

| Region | Horizontal padding | Vertical padding | Item gap |
| --- | --- | --- | --- |
| Global / settings sidebar | outer 8, nav item inner 10 | top 12, bottom 12 | item 2; later titled group `space.section_gap` 16 / 16 |
| Page | `page_padding_x` 48 (Compact 32) | top 48 (home 56; Short 24 / 32), bottom 40 | block 28 |
| Header interior | — | title and description 6; description and filter bar 20; filter bar and content 16 | header buttons 8 |
| Workspace top bar | `layout.workspace_top_bar_padding_x` 14 | height `layout.workspace_top_bar_height` 44 | `layout.workspace_top_bar_gap` 12 |
| Workspace header tabs | `layout.workspace_tab_strip_padding_x` 8 | inside the 44 top bar (minimum `layout.workspace_tab_strip_height` 36) | `layout.workspace_tab_strip_gap` 4 |
| Workspace side panels | `space.panel_padding` 16 / 16 | 16 / 16 | row 2 |
| AI / agent panel headers | `layout.panel_header_padding_x` 12 | height `layout.panel_header_height` 44 | `layout.panel_header_gap` 8 |
| Status bar | `layout.workspace_status_bar_padding_x` 10 | height `layout.workspace_status_bar_height` 24 | `layout.workspace_status_bar_gap` 16 |
| Details column, inspector, info column | 16 | 16 | `space.field_gap` 12, field group 20 |
| Canvas floating layer | 12 / 16 from edges | — | 12 between floating layers |
| Cards | `panel_padding` | `panel_padding` | 16 between cards |

## Header Structure

```
[Back row / breadcrumbs] (detail pages)
Title PageTitle 26/36 600  Count Metadata text.muted          [secondary ≤ 2] [primary action ≤ 1]
Description Body 13/21 text.secondary (≤ 2 lines, max width 640)
[Filter bar]
```

- The primary action is at the far right, with its right edge aligned to the content column's right edge; buttons are vertically centered with the first line of the title.
- Secondary actions are Outline or Ghost, at most two visible, the rest collected into a "…" menu. Under Compact, all secondary actions go into "…".
- The count follows the title 8 apart, for example "项目 24" (Projects 24). When filters are active, the count shows "12 / 24".
- The description is optional; a description shown every time on the same route only needs to be written once, and does not say "Here you can…" ([Copy and Formatting](WRITING.md)).
- Filters, sorting, and view switching belong to the filter bar, not the header button area.
- Home and Welcome use hero areas. Projects uses a title and count above a uniform grid. Assets places the type strip below the header.

## Toolbars

| Toolbar | Height | Position | Content rules |
| --- | --- | --- | --- |
| Filter bar FilterBar | 48 | Below the header, fixed outside the scroll area | Left: SearchField (240–320, stretchable) → type SegmentedControl → other filters (Select); right: sort Select → view switch (icon segmented) → density. Active filters are listed on the second row as Tags with "Clear all". |
| Selection bar SelectionBar | Same as the filter bar | Replaces the filter bar content | Appears with multi-select: left "N selected" + deselect; right bulk actions, with dangerous actions farthest right ([Common Patterns · Multi-Selection and Bulk Actions](PATTERNS.md#multi-selection-and-bulk-actions)) |
| Document toolbar | `space.control_height + font.size_lg` | Fixed above the editor | Keep the filename in the tab and reserve Save for unsaved edits without a conflict. |
| Floating toolbar FloatingToolbar | 44 | Canvas, media viewer | See [Component Interfaces · FloatingToolbar](COMPONENTS.md#floatingtoolbar) |
| Workspace top bar | 44 | Top of the workspace | See Shell Regions above; carries the inline document tabs and the Canvas / Document / Split switch. |

Floating toolbars and ZoomBars use `layout.floating_toolbar_height` 44 with horizontal padding `floating_toolbar_padding_x` 4 and item gap `floating_toolbar_gap` 2. The ZoomBar minimum width is `layout.zoom_bar_min_width` 166.

Controls in the same toolbar group share a height (the `button_height` row of the Size table); when text buttons and icon buttons are mixed, icon buttons are square.

## Splits

| Panel | Default | Range | Collapsed form | Toggle | Persistence |
| --- | --- | --- | --- | --- | --- |
| Global sidebar | 232 | 180–320 | 52 icon rail | `Cmd/Ctrl+\`, command palette | Width, collapsed state |
| Workspace left panel | 232 | 180–420 | Hidden | `Cmd/Ctrl+B` (`workspace.rs:36`), command palette | Width, collapsed state, current tab, per project |
| Workspace right panel (Inspector / AI assistant) | 400 | 320–640 | Collapsed | `Cmd/Ctrl+J`, command palette | Width, current tab and collapsed state, per project |
| Workspace main area | Fills | ≥ 420 | — | — | — |
| Canvas / document split | 50% each | ≥ 320 per side | Close one side | View menu | Ratio, per project |
| Asset folder column | 216 (`home/assets.rs:40`) | Fixed | Hidden | Automatic | — |
| Asset details column | 300 | 260–420 | Hidden | Automatic on selection | Width |
| Media info column | 300 | Fixed | Hidden | `I` | Visibility |

- Implemented with Kit `h_resizable` + `resizable_panel().size().size_range().visible()` (`gpui-base-0.12.0/src/resizable/panel.rs:277-303`); the workspace already follows this (`workspace.rs:1019-1050`, with group IDs distinguished per project).
- Divider: a 1 px hairline at rest; when the pointer enters, a 3 px pill indicator appears (Kit appearance, `gpui-component-0.12.0/src/resizable.rs:26`, `:47-60`); the hit area is 8 px centered on the divider; the cursor is horizontal resize.
- Double-clicking the divider restores the default width.
- Continuous updates during dragging; one write to persistence on release (the same 500 ms debounce as window geometry, `root.rs:683-688`).
- When space runs short, the main area always keeps at least 420. With the assistant in the right panel, follow the existing order: collapse the right panel first, then squeeze the left panel to its minimum width (`fit_side_panels` in `workspace.rs`); with Inspector in the right panel, keep the Inspector's 320 and collapse the left panel first instead, because the object being edited matters more than a browse list. See [User experience and interaction flow](../architecture/modules/project-model.md#user-experience-and-interaction-flows) for the concrete result at 960×700. When space returns, panels collapsed because of insufficient space are restored automatically; panels the user collapsed manually do not reopen automatically.
- Under Compact, manually opening a panel that was collapsed to yield: the panel appears as an overlay above the main area (`Elevation::Panel`, without pushing the main area), and is dismissed by clicking the main area or pressing Esc.
- Dividers are not in the Tab order; keyboard users restore the default through the command palette command "Reset panel widths".

## Scrolling and Sticky Elements

- Each region has only one vertical main scroll container. The header and filter bar sit outside the scroll container and do not scroll with content.
- When content scrolls under a fixed header, the header's bottom edge shows a 1 px `border.hairline`; no line is drawn when not scrolled.
- The only elements allowed to stick inside a scroll container are: table headers, list group headers grouped by date ("Today", "This week"), and log date separators. Sticky elements use the same background as their container and a `border.hairline` bottom edge.
- Fixed at the bottom of a region: Dialog footer, AI input, settings FormActions, wizard footer. When content above them scrolls, the bottom element's top edge shows `border.subtle`.
- Do not nest scrolling in the same direction; the exceptions are horizontal scrolling in code blocks and wide tables.
- Scrollbars use the Kit scrollbar (appearing on hover and while scrolling). Do not hijack the wheel or animate smooth scrolling.
- Returning to a page restores its scroll position, selection, and filter conditions; newly opened pages start at the top.
- Virtualization and loading of long lists are in [Common Patterns · Long Lists](PATTERNS.md#long-lists-and-pagination).

## Breaking the Default Grid

Browse pages, home, and generation results may break the regular grid, and only when all conditions hold:

1. It is the first page / first screen, no search is entered, no filter is applied, and sorting is the default Recent.
2. The highlighted object has genuine primary/secondary weight: recently opened projects, the latest generation result, recommended starter templates. Do not enlarge for decoration.
3. The content area width is ≥ Regular; under Compact everything returns to the regular grid.

| Composition | When | Rule |
| --- | --- | --- |
| Feature row | Home, Continue creating | At Regular width a feature with up to four small projects renders the 2 × 2 feature plus small cards; five or more projects return to the regular 4-column grid. Under Compact use a horizontal scroller. There is no measured-width threshold. |
| Cross-column card | Recommended templates | `col_span(2)`; at most one per row |
| Asymmetric split | Home main column + activity column, detail page 8 + 4, generation result 8 + 4 (large image + variant column) | Primary/secondary ratio is fixed; never 6 + 6 |
| Horizontally scrolling row | Home "Continue creating" under Compact, template collections | Row height fixed, left and right fade masks hint that it scrolls; the mask color is set with `HorizontalScroller::fade_color(Hsla)` and matches the containing surface, such as `home_background()`; keyboard ←/→ moves within the row |

A page breaks the grid at most once (expressive element budget per screen in [Design Language · Expressiveness Tiers](DESIGN_LANGUAGE.md#expressiveness-tiers)).

## Large Screens and Ultra-Wide

- Text, forms, and Dialogs do not get wider with the screen: the reading column stays 720 and the three Dialog widths stay fixed.
- The browse grid stops growing at 1440 and centers; the home main column 1080 + activity column 300 are centered as a whole, 32 apart.
- The canvas and media viewer use all available space.
- At Wide and above, the workspace shows both side panels by default; panel maximum widths stay the same, and extra space goes to the main area.
- Fullscreen mode (native macOS fullscreen) does not change layout rules; it only makes the window larger.

## Multi-Panel Focus

- Only one region has keyboard focus at a time. The region itself does not draw a highlight border; focus is expressed by the focus ring of the focused element inside it.
- A selected item in a non-focused region shows as "inactive selection": `state.selected` background, `text.primary` text, not `accent.text`; it returns to the accent color when the region gains focus. A selected node in the canvas that loses focus uses a `border.focus` stroke at 50% opacity.
- `F6` / `Shift+F6` cycle region focus in the order "sidebar → left panel → main area → right panel → status bar"; focus lands on the last focused element in that region, or the first focusable element when there is none. No `F6` binding is currently registered.
- When a panel is opened with a shortcut, focus moves into the panel (the AI panel lands in the input); when closed with a shortcut, focus returns to the element that was focused before opening.
- `Esc` inside a region first closes that region's temporary interface (menu, Popover, inline edit); when there is none, focus returns to the main area.
- Clicking anywhere inside a region gives that region focus; scrolling does not change focus; focus does not move during a drag and moves to the target region on drop.
- Region shortcuts work only while the region has focus (Delete on the canvas, formatting shortcuts in a document); global commands (`Cmd/Ctrl+K`, `Cmd/Ctrl+P`, `Cmd/Ctrl+,`) always work. While a text input has focus, text editing shortcuts take precedence over panel shortcuts: in the document editor `Cmd/Ctrl+B` is bold (`library/rich-text/src/editor.rs:509`) and must not also toggle the left panel.
