# Openflow Design Language

This document specifies the visual and motion language of the Openflow desktop app: principles, expressiveness tiers, the use of color and accent color, typography roles, material and elevation, corner radius, spacing rhythm, icons, and the complete motion tokens and GPUI feasibility boundaries. All values are named as theme tokens, so switching palette, style, or appearance changes the look uniformly through tokens. To find rules by scenario, see the [design documentation index](README.md).

- The 30 existing color tokens, geometry tokens, size tables, and measured values for each control are owned by the [Design Spec](DESIGN_SPEC.md); this document only references them.
- Which component to use in which scenario, overlay and form rules, and interaction in each state are owned by the [Interaction Guidelines](UX_GUIDELINES.md).
- The interfaces of shared components and the Rust placement of new tokens are owned by [Component Interfaces](COMPONENTS.md).
- The goals each screen must reach are owned by [Screen Goals](SCREENS.md).
- Shell regions, page archetypes, splits, and window sizes are owned by [Page Layout](LAYOUT.md); presentation of images, video, and audio by [Media Presentation](MEDIA.md); common interaction patterns such as search, multi-select, drag and drop, long tasks, AI, and the canvas by [Common Patterns](PATTERNS.md); copy tone and data formats by [Copy and Formatting](WRITING.md).

Sizes are GPUI logical px. Tokens or APIs marked **NEW** do not yet exist in `library/theme/src/`; [Component Interfaces · New Theme Tokens](COMPONENTS.md#new-theme-tokens) gives their placement.

## Principles

Openflow is a workbench for inspiration and creation. The interface has two layers: the **tool layer** (toolbars, menus, settings, forms, logs, status bar) is calm and precise, receding behind the work; the **content layer and creation moments** (home, project covers, canvas, media, generation results, first run, empty states) have expression and warmth. The tool layer is restrained so the content layer can shine, not so every screen looks like the same console. Pages look different by purpose, and how much personality each surface may have is decided by [Expressiveness Tiers](#expressiveness-tiers).

| Principle | Rule | What it looks like when violated |
| --- | --- | --- |
| Calm tools, expressive work | The tool layer uses only neutral colors and one accent color; color, gradients, large type, generated graphics, and celebration motion are reserved for the content layer and creation moments, taken according to the expressiveness tier. | Settings pages covered in gradients; or home, projects, assets, and plugins are all the same gray card grid, so it does not read as a creation tool. |
| Pages differ by purpose | Each page is composed according to its [page archetype](LAYOUT.md#page-archetypes): home stars the greeting and input, browse pages star the work images, settings pages star the form, the canvas stars the work. | Screenshots of home, projects, assets, and plugins are indistinguishable when scaled down. |
| One protagonist per screen | At most one solid primary button and at most one hero element per screen (greeting area, feature row, large image, generated graphic, generation result). Other actions drop to Outline / Ghost. | The connectors page has three solid blue buttons on one screen; home has a gradient background, an illustration, and celebration animation at the same time. |
| Rhythm and contrast | Spacing uses only fixed steps on the 4 px grid; panel bottoms, content left edges, and action right edges align to the same set of lines; the content layer uses size contrast to create weight: one large, a few small. | Left and right columns do not share a bottom edge; all cards are the same size and all headings the same size, so the page has no center of gravity. |
| Hierarchy through light, not lines | Raised surfaces are expressed with shadows and a top inner highlight; inside a single surface, hairline dividers separate content without a second ring of borders. | Double borders on cards within cards; dark menu edges look muddy. |
| Motion explains change and celebrates completion | Input feedback is immediate; state changes are short and directional; the screen is still when idle. Creation milestones (first project, generation complete, export complete) get one brief celebration that never delays the next action. | An animation plays before a menu opens; connections keep flowing when idle; confetti on every save. |
| Every state is complete | Empty, loading, error, and success are designed compositions that say what happened and what to do next; empty states in the content layer carry generated art. | 600 px of blank space with a single line of gray text. |
| Precision | Numbers align in a monospace font; icon and shortcut columns align across a whole menu group; controls in the same row share a height. | A 28-high input and a 32-high select on the same row. |
| Speak like a person | Copy is written for creators: start with a verb, state the result, never blame the user; creation moments can be warm while the tool layer stays brief ([Copy and Formatting](WRITING.md)). | "操作失败（-3）" (Operation failed (-3)); "恭喜您！！！" (Congratulations!!!). |

## Expressiveness Tiers

Each type of surface has a fixed expressiveness tier. The tier decides which expressive tools may be used and how many expressive elements may appear on the same screen. When a screen consists of several regions (workspace = E0 top bar + E1 file tree + E2 canvas), each region takes from its own tier, and the whole screen may not exceed 3 expressive elements in total.

| Tier | Name | Surfaces | Allowed | Not allowed |
| --- | --- | --- | --- | --- |
| E0 | Tools | Settings pages, forms, Dialog, menus, Popover, Tooltip, logs, tables, status bar, workspace top bar and tab strip, canvas toolbar, command palette | Neutral and accent budgets; status colors; functional motion | Gradients, generated graphics, `Display` / `Hero` type sizes, celebration, category-color areas |
| E1 | Content | Projects page, assets page, plugins page, document editor, AI conversation, inspector, file tree | Work-image-led cards; category-color marks; curated cover art; one feature row or mixed sizes; `SectionTitle`; brief first-screen browse reveal | Page-background gradients, `Display` / `Hero` type sizes, particle-tier celebration |
| E2 | Creation | Canvas, generation results, media viewer, home input area | Category-colored nodes; `accent_glow()` active glow; generation reveal motion; one `accent_gradient()` generate button; result-first asymmetric composition; glow-tier celebration | Page-background gradients, illustrations |
| E3 | Showcase | Home greeting area, welcome page, first run, empty project, empty asset library, About brand card, AI assistant empty state | `Display` / `Hero` type sizes; `hero_wash()`; generated graphics; staggered first reveal; particle-tier celebration | Stacking beyond the budget |

| Tier | Expressive element cap per screen |
| --- | ---: |
| E0 | 0 |
| E1 | 1 |
| E2 | 2 |
| E3 | 3 |

Expressive elements counted toward the budget: the `hero_wash()` background, an `accent_gradient()` button, generated graphics, a `Display` / `Hero` heading, a running celebration, a feature row or cross-column card, `accent_glow()` outer glow (the glow of active connections as a whole counts as one). The work itself (thumbnails, cover images, media, node category colors, generation result images) does not count. The solid `home_background()` is a page canvas, not an expressive background, and does not count.

### Expressiveness Tools

All procedural tools are driven by theme tokens and adapt to palette, style, and appearance; curated E1/E3 showcase surfaces (`Welcome`, `CoverArt`, page-level `EmptyState`, and the AI empty banner) may additionally use pre-sized Light/Dark studio art from `resources/art/` (≤ 1 MiB total budget). `CoverArt`, page-level `EmptyState`, and the Welcome hero keep a `GenerativeArt` decode fallback underneath. The Welcome hero shows its studio arch uncropped at `4:3` beside the content in a rounded art card.

| Tool | Token / API | Usage | GPUI basis |
| --- | --- | --- | --- |
| Accent gradient | **NEW** `AppTheme::accent_gradient()`: `accent.default` → an even mix of `accent.default` and `category(Language)`, angle 135° | Fill of at most one "Generate / Run" primary button per E2 / E3 screen; generation progress bar fill | `linear_gradient` (`gpui-pre-0.3.15/src/color.rs:865`); `Background` can convert to `Fill` (`style.rs:887`) |
| Glow | `accent_glow()` | Active connections, selected nodes, outer frame of a just-finished generation result | Colored `box_shadow` |
| Category colors | `category(Category)` | Node top strip, asset type badge, generation result source mark, asset page type count dot | — |
| Type size contrast | `Display` 32/40, **NEW** `Hero` 40/48 | At most one place per E3 screen; the ratio of the largest type size on that screen to body text ≥ 2.4 | Typography roles |
| Image-led | MediaCard ([Media Presentation](MEDIA.md#thumbnails-and-aspect-ratios)) | Browse page cards are led by the image, with text below or on a bottom fade mask | `img` + `ObjectFit::Cover` (`style.rs:29-40`) |
| Layout rhythm | Feature rows, cross-column cards, 8 + 4 asymmetric split ([Page Layout · Breaking the Default Grid](LAYOUT.md#breaking-the-default-grid)) | Browse page first screen, home, generation results | `grid_cols` / `col_span` / `row_span` (`styled.rs:752`, `:836`, `:878`) |
| Generated graphics | **NEW** `GenerativeArt` ([Component Interfaces](COMPONENTS.md#generativeart)) | Project cover fallback, E3 empty state, Welcome hero decode fallback | `canvas()` (`elements/canvas.rs:10`) + `PathBuilder::cubic_bezier_to` / `arc_to` (`path_builder.rs:185`, `:196`) + `paint_path` accepting gradients (`window.rs:5252`) |
| Celebration | **NEW** `Celebration` ([Component Interfaces](COMPONENTS.md#celebration)) | Creation milestones | `with_animation` (`elements/animation.rs:98`); particles are drawn by `paint_quad` inside `canvas()` (`window.rs:5140`) |
| Warm copy | [Copy and Formatting](WRITING.md) | Greetings, empty states, completion notices | — |

### Generative Art

- Seeded (hash of project ID, asset ID, route name), identical for the same object every time.
- The composition is fixed at 3–5 shapes: one large disk (`arc_to` closed), one or two ribbons (a band enclosed by `cubic_bezier_to`), and a small patch of dots. Coordinates are normalized to 0–1 and scale with the container size.
- Colors take the hue pair of `cover_gradient(seed)` and one `category()` color at 18%–35% opacity, layered on `surface.sunken`; Light / Dark are evaluated separately from tokens.
- Static, does not move when idle; contains no text; treated as decoration for accessibility.
- Paths are rebuilt only when size or seed changes.

### Celebration

| Milestone | Tier | Form |
| --- | --- | --- |
| First project created | Particle tier | Plays once on the start hint at the center of the canvas after entering the workspace |
| New user's first successful generation | Particle tier | Plays on the result frame |
| A generation result the user is viewing completes | Glow tier | `accent_glow()` 0 → 1 → 0 outside the result frame while the image fades in |
| All nodes in a run succeed | Glow tier | Completion state of the RunBar multi-state button + one glow |
| Export complete | Icon confirmation | Icon confirmation + Toast "打开所在文件夹" (Open Containing Folder) |

- Glow tier: outer glow opacity 0 → 1 over `motion.normal` + `easing_enter`, hold `motion.normal`, then back to 0 with `motion.slow` + `easing_exit`.
- Particle tier: glow tier + 8 four-px rounded square dots, colored in turn from `accent.default` and five category colors with distinct hues, moving outward 16–28 px from the center of the triggering element along evenly divided angles and fading out, `motion.slow` + `easing_exit`, played once.
- Reduced motion: keep only the glow opacity change (`ReducedMotion::Continue`); no particles.
- Limits: particle tier only for the first two rows above (first project, first successful generation); each object celebrates once; at most once in any 10 seconds; routine operations (save, copy, settings change) do not celebrate; no sound; never fullscreen; never covers or intercepts input.

### Preventing Sameness

1. **Pages that must have a distinctive header**: home (E3 greeting area), welcome page (E3), projects page (count badge above a uniform cover grid), assets page (type count strip + media-first grid), empty project canvas (E3 empty state). Settings, plugins, and logs keep the standard header as a deliberate contrast.
2. **When the default grid may be broken**: see [Page Layout · Breaking the Default Grid](LAYOUT.md#breaking-the-default-grid). As soon as search, filtering, or sorting changes, return to the regular grid so results stay predictable.
3. **No adjacent repetition**: two adjacent blocks on the same page do not use the same composition (for example two consecutive card grids of the same size); the second block becomes a list, a horizontally scrolling row, or cards of a different size.
4. **Silhouette test**: during acceptance, scale the home, projects, assets, plugins, and welcome routes to 240 wide side by side; any two pages must be distinguishable by outline. When they are not, the lower-tier page adjusts its expressive elements or composition.
5. **Budget first**: when over the [expressive element cap](#expressiveness-tiers), remove decoration first (backgrounds, illustrations), then motion, and keep the work and the primary action.

## Color

### Roles and Budgets

Token values are in [Design Spec · Color Tokens](DESIGN_SPEC.md#color-tokens-and-rust-mapping). The table below specifies where each color category may appear.

| Color | Allowed | Forbidden |
| --- | --- | --- |
| `accent.default` | One solid primary action per screen; current navigation and selection indicators; progress fills; switch on state | Decorative strokes, info-card outlines, category colors |
| `accent.text` | Links, selected item text, clickable emphasized text | Body-text emphasis |
| `accent.subtle` | User message bubbles, selected row backgrounds, empty-state icon containers | Large card backgrounds |
| `border.focus` | Keyboard focus rings | Selection, hover |
| `status.*` | Status dots, status text, error strokes, dangerous actions | Categories, decoration, brand |
| Category colors (NEW, see below) | Canvas node type icons and top color strip, type icons in the add-node menu, asset type badges and asset page type count dots, generation result source marks ([Icons and Illustrations · Color and State](ICONOGRAPHY.md#color-and-state)) | Shell controls, navigation, menu command icons |
| Gradients | Project cover fallbacks; E2 / E3 generate primary buttons (`accent_gradient()`); E3 hero elements and generated graphics | E0 surfaces, tables, ordinary buttons |

Accent budget: on any screen, `accent.default` may simultaneously mark only "one solid primary action + the current selection + keyboard focus". A second action that needs emphasis uses Outline.

### Derived Colors

The custom palette import format requires exactly 30 tokens (`library/theme/src/registry.rs:192-195` returns `PaletteError::MissingToken` for missing tokens), so new colors are always derived from existing tokens after `AppTheme::resolve` and never enter the palette file. Derived formulas are fixed, so custom palettes automatically get the same semantics.

| Token | Derived from | Usage |
| --- | --- | --- |
| **NEW** `border.strong` | Resolved `border.default` mixed toward `text.muted`: 35% in Light, 38.5% in Dark | Interactive card hover border, segmented control track border |
| **NEW** `AppTheme::border_control()` | Resolved `border.default` and `text.muted` mixed in sRGB (Light 25% / 75%, Dark 23.4% / 76.6%), then `raise_contrast(..., [surface.sunken, surface.panel, surface.raised], 3.0, mode)` | Resting stroke of Input, Textarea, Select, NumberField, and SelectTrigger, and the neutral off-state track fill and stroke of SwitchField (1 px in both styles); built-in values are Graphite Light `#888888` / Dark `#787878`, Paper Light `#8F8577` / Dark `#81786B`, Tide Light `#7E8B9D` / Dark `#6E7A92` |
| **NEW** `border.hairline` | `text.primary` at Light 7% / Dark 8% opacity | Row dividers inside a surface, table header bottom line |
| **NEW** `accent.glow` | `accent.default` at 14% opacity | Glow under active canvas connections, outer glow of selected nodes |
| **NEW** `AppTheme::home_background() -> Hsla` | Solid `surface.canvas` mixed 65% toward `surface.panel` in Light; mixed 20% toward `surface.raised` in Dark | Populated Home page background; shell panels, node cards, and the workspace canvas keep `surface.panel`, `surface.node`, and `surface.canvas` |
| **NEW** `surface.scrim_soft` | `surface.scrim` opacity × 0.6 | Non-blocking centered overlays such as the command palette and quick open |
| **NEW** `status.danger_surface` | `status.danger` at Light 10% / Dark 16% opacity | Icon container of dangerous confirmations, fill of hold-to-confirm |
| **NEW** category colors `category(Category)` | Fixed hue, saturation and lightness by appearance (table below) | Node types, asset types |

Category colors (fixed hues, independent of palette; Light S 55% L 45%, Dark S 60% L 68%):

| `Category` | Hue | Used for |
| --- | ---: | --- |
| `Text` | Neutral, uses `text.secondary` | Notes, documents |
| `Language` | 245° indigo | LLM nodes |
| `Image` | 36° amber | Image nodes, image assets |
| `Video` | 345° rose | Video nodes, video assets |
| `Audio` | 176° cyan | Audio nodes, audio assets |
| `Tool` | 275° purple | Tool and plugin nodes |

Category colors appear as a 2 px top strip and a 14 px icon, never as an area background. Category colors do not themselves carry state: running, failed, and other states still use status dots and `status.*`.

### Gradients

GPUI provides only linear gradients `linear_gradient(angle, from, to)` (`gpui-pre-0.3.15/src/color.rs:865`), and background types are only Solid / LinearGradient / PatternSlash / Checkerboard (`color.rs:745-750`); there is no radial gradient. All gradients in the design language are two-color linear gradients; when a "halo" look is needed, layer two low-opacity linear gradients at different angles, or fill with a gradient using `paint_path` in a custom `Element` (`window.rs:5252` accepts `impl Into<Background>`).

| Name | Definition | Where it appears |
| --- | --- | --- |
| **NEW** `AppTheme::cover_gradient(seed: u64)` | Picks two adjacent hues from the project ID hash (28°–44° apart), Light L 82%→72% S 45%, Dark L 30%→22% S 40%, angle 135° | Theme palette previews; `CoverArt` uses `curated_cover_gradient` ([CoverArt](COMPONENTS.md#coverart)) |
| **NEW** `AppTheme::hero_wash()` | `accent.default` 8% → transparent, angle 160°; second layer `category(Language)` 6% → transparent, angle 220° | About brand card, AI assistant empty state ([BrandBackdrop](COMPONENTS.md#brandbackdrop)) |

## Typography

Font family, size, and line height are read through `StyleTokens::typography(role, size)` according to the role table in [Design Spec · Typography](DESIGN_SPEC.md#typography). Rules:

- Weights are only 400 / 500 / 600, never 700. Headings do not use true bold.
- Adjacent hierarchy steps span at most two levels: when a 26 page title is directly followed by a 13 subtitle, the subtitle uses `Navigation` 13/20 with `text.secondary`, not 12.
- Changing numbers (progress percentages, counts, cost, timestamps, file sizes) use the `Metadata` or `Code` role. The monospace family in these two roles has tabular glyphs, so digit widths match and numbers do not jitter.
- A table row uses only one font size; the first column expresses hierarchy with weight 500 rather than a larger size.
- Technical identifiers in paths, IDs, shortcuts, and model names use `Code` / `Shortcut`.

New roles:

| Role | Font | Size / line height | Weight | Usage |
| --- | --- | --- | --- | --- |
| **NEW** `TypographyRole::Display` | System UI | 32 / 40 | 600 | Home greeting; at most one place per screen |
| **NEW** `TypographyRole::Body` | System UI | 13 / 21 | 400 | Page descriptions, empty-state descriptions, card descriptions, table cells |
| **NEW** `TypographyRole::Hero` | System UI | 40 / 48 | 600 | Main title of the welcome page and first run; only for E3, at most one place per screen, not on the same screen as `Display` |

`Body` 13/21 fills the reading step between 12/18 `Caption` and 14/20 `Control`, and is used for all explanatory text of two lines or more.

## Material and Elevation

Elevation is expressed by surface color, border, shadow, and top inner highlight together. Shadows read `AppTheme::shadow(Elevation)` (`library/theme/src/app_theme.rs:71`).

| Elevation | Surface | Border | Shadow | Typical elements |
| --- | --- | --- | --- | --- |
| L0 base | `surface.canvas` | — | — | Window, page blank, canvas |
| L1 panel | `surface.panel` | `border.subtle` between adjacent panels | Precision none; Tactile `Elevation::Panel` | Sidebar, top bar, status bar, AI sidebar |
| L2 card | `surface.panel` | `border.default` | None at rest; interactive card hover `Elevation::Node` | Settings card, project card, asset card |
| L2' inset | `surface.sunken` | none | — | In-card tables, code blocks, detail areas, inputs |
| L3 control | `surface.raised` | `border.default` (Precision) | `Elevation::Control` | Outline buttons, segmented selected item |
| L4 overlay | `surface.raised` | `border.default` | `Elevation::Popover` | Menus, Popover, popup layers other than Tooltip, Toast |
| L5 modal | `surface.raised` | `border.default` | **NEW** `Elevation::Overlay` | Dialog, AlertDialog, command palette, Sheet |

Rules:

- **No bordered cards inside cards**. Inside a card, tables, lists, and detail areas use the L2' inset, or sit directly on the card face separated by `border.hairline`.
- **Raised surfaces in dark mode must have a top inner highlight**. Precision's `highlight.offset_y` is 0 and `top_highlight()` returns `None` (`app_theme.rs:95-108`), which makes dark menu and dialog edges muddy. L4 and L5 append a 1 px `effect.highlight` inner highlight in Dark mode regardless of style (**NEW** `AppTheme::floating_shadow(Elevation)`).
- **Draw each edge once**: borders and shadows do not add a second translucent stroke; table row lines are drawn uniformly by the row component.
- Backdrop blur: GPUI 0.3.15 element styles have no backdrop blur field (`gpui-pre-0.3.15/src/style.rs:180-330` has only `opacity`, `box_shadow`, `background`, etc.), only the window-level `WindowBackgroundAppearance::Blurred` (`platform.rs:3011`). `material.backdrop_blur` is not consumed, so Tactile overlays are always solid fill + shadow + inner highlight.

**NEW** `Elevation::Overlay` values: Precision blur 32, y-offset 12, spread −8; Tactile blur 56, y-offset 24, spread −12; color `effect.shadow`.

## Corner Radius

Corner radii use `style.radius.*` ([Design Spec · Geometry](DESIGN_SPEC.md#geometry-spacing-and-shadow-mapping)), with one new step:

| Token | Precision | Tactile | Usage |
| --- | ---: | ---: | --- |
| **NEW** `radius.overlay` | 10 | 16 | Outer frame of Dialog, AlertDialog, command palette, Sheet |
| **NEW** `radius.card` | 8 | 14 | Project card, asset card, settings card, empty-state container |

Nesting rule: inner radius = max(0, outer radius − inner padding), rounded to the nearest token step. Example: a section inside a dialog with `radius.overlay` 10 and 12 px inner padding uses `radius.xs`; when a focus ring extends 2 px outward, the radius increases by 2.

## Spacing Rhythm

- All spacing uses the 4 px grid: 2, 4, 6, 8, 12, 16, 20, 24, 32, 40, 48. 6 is used for compact control gaps between a label and a control, between an icon and text, and between related controls.
- Closer relationships get smaller spacing: label to control 6; between fields 12; between field groups 20; between cards 16; between page sections 28.
- Precision and Tactile share the updated component spacing: `space.panel_padding` 16 / 16, `space.section_gap` 16 / 16, `space.control_height` 32 / 32, `space.control_padding_x` 10 / 10, `space.control_gap` 8 / 8, and `space.row_height` 32 / 32. `space.panel_gap` and `space.panel_inset` are 0 / 8, `space.node_padding` is 12 / 14, and `space.field_label_gap` 6, `space.field_detail_gap` 4, `space.field_gap` 12, and `space.row_padding_y` 10 are identical in both styles. Both styles default to `Size::Medium`.
- Page-level sizes are unified as layout tokens (**NEW** `style.layout`), with no literals in views:

| Token | Value | Usage |
| --- | ---: | --- |
| `layout.page_padding_top` | 48 | Page top padding (home 56 comes from `page_padding_top_hero`) |
| `layout.page_padding_top_hero` | 56 | Home |
| `layout.page_padding_x` | 48 | Page left and right padding |
| `layout.page_padding_bottom` | 40 | Page bottom padding |
| `layout.section_gap` | 28 | Page section spacing |
| `layout.reading_width` | 720 | Reading column: settings and form pages; Home quick-start four- or two-column breakpoint |
| `layout.wide_width` | 1080 | Wide column: projects, assets, plugins, home main column |
| `layout.sidebar_width` | 232 | Default navigation sidebar width |
| `layout.sidebar_min_width` / `sidebar_max_width` | 180 / 320 | Drag-to-resize bounds |
| `layout.rail_width` | 52 | Width when the sidebar collapses to an icon rail |
| `layout.activity_width` | 300 | Home right activity column |
| `layout.agent_panel_width` | 400 | Default AI sidebar width |
| `layout.dialog_sm` / `dialog_md` / `dialog_lg` | 360 / 440 / 560 | Three dialog widths |
| `layout.overlay_edge_margin` | 24 | Minimum distance between an overlay and the window edge |
| `layout.workspace_top_bar_height` / `workspace_top_bar_padding_x` / `workspace_top_bar_gap` | 44 / 14 / 12 | Workspace top bar |
| `layout.workspace_tab_strip_height` / `workspace_tab_strip_padding_x` / `workspace_tab_strip_gap` | 36 / 8 / 4 | Workspace document tab strip |
| `layout.workspace_status_bar_height` / `workspace_status_bar_padding_x` / `workspace_status_bar_gap` | 24 / 10 / 16 | Workspace status bar |
| `layout.panel_header_height` / `panel_header_padding_x` / `panel_header_gap` | 44 / 12 / 8 | AI, agent, and history panel headers |
| `layout.floating_toolbar_height` / `floating_toolbar_padding_x` / `floating_toolbar_gap` | 44 / 4 / 2 | Canvas FloatingToolbar and ZoomBar |
| `layout.zoom_bar_min_width` | 166 | ZoomBar minimum width |
| `layout.form_actions_height` | 56 | FormActionsBand footer |
| `layout.settings_slider_width` / `settings_value_width` / `accent_input_width` | 192 / 64 / 120 | Settings appearance and general controls |
| `layout.instructions_textarea_height` / `memory_textarea_height` / `developer_prompt_height` | 160 / 128 / 192 | Settings textareas |
| `layout.about_description_max_width` | 480 | About description |
| `layout.candidate_card_width` / `candidate_thumbnail_height` | 240 / 124 | Canvas candidate strip cards |
| `layout.project_table_row_height` | 44 | Projects table rows |
| `dialog.header_padding_x` / `header_padding_y` | 16 / 12 | Dialog header |
| `dialog.body_padding` | 16 | Dialog body |
| `dialog.footer_padding_x` / `footer_padding_y` | 16 / 12 | Dialog footer |
| `dialog.action_gap` | 8 | Dialog footer action gap |
| `dialog.alert_padding` / `alert_gap` | 20 / 14 | AlertDialog padding and block gap |

Sidebar groups use the component spacing token `space.section_gap` 16 / 16 above later titled groups; `layout.section_gap` 28 remains page-level only.

## Icons

The complete icon and illustration spec (sources, style, sizes, color, concept table, adding process, brand marks, generated graphics) is in [Icons and Illustrations](ICONOGRAPHY.md). Key points:

- The icon set is Lucide (`gpui_kit::component::IconName`), with no other styles mixed in. Sizes follow the `icon` row of the Size table 12/14/16/18; page-level empty states 32; brand marks use `logo_mark` (`crates/ui/src/assets.rs:124`).
- Icon color follows the foreground color of the text it sits with; only category icons and status icons are colored.
- Icon-only buttons are square, with a side length equal to the button height of the same size, and must have an accessible name and Tooltip.
- As soon as one item in a menu or list group has an icon, the whole group has icons; when no item has one, no icon column is reserved.
- Directional icons (chevrons, arrows) rotate with `Icon::rotate` (`gpui-component-0.12.0/src/icon.rs:233`); icons are SVG and can be scaled and rotated (`gpui-pre-0.3.15/src/elements/svg.rs:69`).

## Cursors

Buttons, checkboxes, switches, menu items, tabs, selectable list rows, and cards use the default arrow; links and text that behaves like a link (`Link` buttons, clickable text in body copy) use the pointing hand. Editable text uses I-beam, canvas panning uses grab, split resizing uses the corresponding resize cursor, and disabled controls keep the arrow. The basis is rule 3 of the component design rules in `crates/AGENTS.md`.

## Motion

### Motion Tokens

Motion tokens change with style: Precision is faster and more direct, Tactile slightly longer and softer. Tokens live in **NEW** `style.motion` (a new field of `StyleTokens`, see [Component Interfaces](COMPONENTS.md#new-theme-tokens)) and project to gpui-component's `Theme::motion`.

| Token | Precision | Tactile | Usage |
| --- | ---: | ---: | --- |
| `motion.instant` | 0 ms | 0 ms | Menu, Tooltip, Popover appearance; keyboard highlight movement; hover and pressed overlays |
| `motion.fast` | 100 ms | 120 ms | Overlay and Toast exit; focus ring fade-in; icon replacement; fade cap under reduced motion |
| `motion.normal` | 160 ms | 200 ms | Switch thumb, segmented indicator, selected background, dialog and Sheet entrance, status color transition |
| `motion.emphasis` | 240 ms | 280 ms | Content swap, container height change, expand/collapse, multi-state button width |
| `motion.slow` | 300 ms | 340 ms | Sidebar collapse, shared element from thumbnail to preview, generation reveal |
| `motion.hold` | 1000 ms | 1000 ms | Hold-to-confirm fill duration |
| `motion.confirm_hold` | 1600 ms | 1600 ms | Completion state (check) dwell time |
| `motion.stagger_step` | 24 ms | 30 ms | Stagger interval |
| `motion.stagger_max_items` | 8 | 8 | Maximum number of items in the stagger |
| `motion.distance_short` | 4 px | 4 px | Dialog entrance offset, Toast offset |
| `motion.distance_medium` | 8 px | 8 px | Content swap offset, first-paint reveal offset |

Easing curves (same in both styles; shapes match the three default curves in gpui-component, `gpui-component-0.12.0/src/theme/motion.rs:31-36`):

| Token | cubic-bezier | Usage |
| --- | --- | --- |
| `motion.easing_enter` | (0.16, 1, 0.3, 1) | Entrance, expand: fast to target, slow to settle |
| `motion.easing_exit` | (0.4, 0, 1, 1) | Exit, collapse |
| `motion.easing_move` | (0.2, 0, 0, 1) | Position and size moving between two stable states |
| Linear | — | Only for loading spinners and constant-speed progress |

Springs (`gpui_kit::base::Spring`, `gpui-base-0.12.0/src/motion.rs:563`):

| Token | Parameters | Usage |
| --- | --- | --- |
| `motion.spring_control` | response = `motion.normal`, critically damped | Switch thumb, checkbox check, hold-to-confirm rollback |
| `motion.spring_move` | response = `motion.slow`, damping 0.85 | Progress approaching a value, segmented indicator, interruptible position changes |

Damping 0.85 overshoots by about 0.6%, visually imperceptible. Beyond that, **overshoot is not allowed**: bounce, spring-back, and rubber-banding are not part of this language.

Duration principles:

- Direct input feedback (hover, press, keyboard highlight, menu appearance) is `motion.instant`.
- Exit is shorter than entrance: overlay entrance `motion.normal`, exit `motion.fast`.
- No regular transition exceeds `motion.slow`; a transition that cannot be skipped must not exceed 350 ms.
- Input is not disabled during animation; new input from the same source continues from the current sampled value rather than restarting from the old endpoint. GPUI's `transition` continues from the sampled value at the moment the target changes (`gpui-base-0.12.0/src/motion.rs:360-366`), and `spring` preserves velocity (`motion.rs:563`), satisfying this rule.
- Zero frames when idle: no looping animations except running progress and loading indicators; looping animations stop when the window loses focus (`crates/ui/AGENTS.md` "No idle redraw loops").

### Reduced Motion

The system reduce motion setting is read by gpui-base at initialization into `App::reduce_motion`: macOS reads `NSWorkspace.accessibilityDisplayShouldReduceMotion`, Windows reads `SPI_GETCLIENTAREAANIMATION`, and Linux uses the XDG portal and follows changes continuously; macOS and Windows only read it when `apply_system_reduce_motion` is called (`gpui-base-0.12.0/src/reduce_motion.rs:1-30`, `:68`, `:156-165`). The app calls `apply_system_reduce_motion` once when a window regains activation, so setting changes on macOS / Windows take effect on the next activation.

The prescription for reduced motion is **replacement, not deletion**:

| Channel | Normal | Reduced motion | GPUI mechanism |
| --- | --- | --- | --- |
| Offset, size, width/height, rotation | By token | Immediate | `Transition` defaults to `ReducedMotion::Finish` (`gpui-base-0.12.0/src/motion.rs:108-111`) |
| Opacity (content swap, overlays, Toast, icon replacement) | By token | Kept, duration min(original, `motion.fast`) | `Transition::reduced_motion(ReducedMotion::Continue)` (`motion.rs:113`, `:139-148`) |
| `with_animation` keyframes | By token | One-shot animations show the final state; looping animations show the first frame and schedule no frames | `gpui-pre-0.3.15/src/elements/animation.rs:92`, `:433-440` |
| `Presence` enter/exit (Kit Dialog) | Fade + offset | Appear and disappear immediately | `motion/presence.rs`; Kit Dialog shows the final state directly under reduced motion (`gpui-component-0.12.0/src/dialog/dialog.rs:594-613`) |
| Springs | By token | Immediate | `animation.rs:326-331`, `gpui-base-0.12.0/src/motion.rs:770` |
| Looping indicators (loading, thinking) | Spin / pulse | Static icon + text ("加载中…" Loading…, "思考中…" Thinking…) | `MotionPolicy::allows_ambient()` (`crates/ui/src/motion.rs:34`) |

The state change itself completes and becomes visible in the same frame; reduced motion only changes the transition method, never delays the result.

### GPUI Feasibility Boundaries

All motion patterns use only the capabilities in the "Available" column below.

| Capability | Conclusion | Basis |
| --- | --- | --- |
| Element-level scaling, rotation | **Not available**. `Style` has no transform field, only `opacity` | `gpui-pre-0.3.15/src/style.rs:180-330` (`opacity` at `:302`) |
| SVG / icon scaling and rotation | Available | `Icon::transform`, `Icon::rotate` (`gpui-component-0.12.0/src/icon.rs:221,233`); `Svg::with_transformation` (`gpui-pre-0.3.15/src/elements/svg.rs:69`) |
| Linear gradients | Available | `linear_gradient` (`color.rs:865`) |
| Radial gradients | **Not available** | `BackgroundTag` (`color.rs:745-750`) |
| Hover / pressed styles | Available, but they are **discrete** styles with no transition; `hover` can be set only once per element | `div.rs:866-871` (`debug_assert!("hover style already set")`), `div.rs:1608` |
| Hover boolean listeners | Available | `on_hover` (`div.rs:699`) |
| Mouse position tracking | Available, but every move requires redrawing the view it belongs to | `on_mouse_move` (`div.rs:303`), `Window::mouse_position` (`window.rs:3793`) |
| Numeric transitions (interruptible, reversible), springs, keyframes, enter/exit, stagger | Available | `transition` (`gpui-base-0.12.0/src/motion.rs:368`), `spring` (`:563`), `animate_keyframes` (`:516`), `Presence` (`motion/presence.rs:28`), `Stagger` (`motion/stagger.rs:12`) |
| Color interpolation | Available, but per-channel HSLA linear interpolation, suitable only for near-grayscale | `gpui-base-0.12.0/src/animation.rs:127-138` |
| Kit dialog entrance | `DialogEntrance::{SlideDown, Fade, FadeSlide, None}`, offset uses `motion.distance_short` | `gpui-component-0.12.0/src/dialog/entrance.rs:14-26`, `dialog.rs:724-730` |
| Kit sidebar collapse | Built-in 200 ms `ease_in_out_cubic` clip-width transition; the duration is a Kit constant and does not read the theme | `gpui-component-0.12.0/src/sidebar/mod.rs:30`, `:555-570` |
| Kit menus, Popover | No enter/exit animation; opening and closing are immediate | The only Kit files using `transition` / `Presence` are dialog, root, grid_layout, resizable, input/group, progress, message_scroller, attachment |
| Kit motion tokens | `Theme::motion: MotionTokens`, fields public but the struct is `#[non_exhaustive]`, so only default-valued fields can be modified | `gpui-component-0.12.0/src/theme/motion.rs:7-21`, `theme/mod.rs:228` |

Four replacement rules follow:

1. **Press feedback does not scale**. Pressing uses the `state.pressed` overlay (discrete `active` style); under Tactile the `Elevation::Control` shadow is also removed to create a "pressed in" look; when emphasis is needed, scale the icon inside the button (SVG), not the button itself.
2. **Hover is immediate, state changes interpolate**. Hover and pressed overlays use discrete `hover` / `active` and appear immediately, consistent with native macOS controls; changes driven by app state (selection, switch, check, enable, save status) interpolate a 0–1 `f32` mix factor with `transition` and compose the color from the factor. Do not interpolate two `Hsla` values with different hues directly.
3. **No cursor spotlight**. A radial spotlight following the mouse requires radial gradients and a full-view redraw on every pointer move, both unavailable. Instead, a card hover swaps the stroke to `border.strong` and adds an `Elevation::Node` shadow (discrete, immediate).
4. **Expanding and collapsing animate opacity first, then height**. Height interpolation triggers layout every frame (`EffectTransition` in `gpui-base-0.12.0/src/animation.rs:160-245` reflows by changing styles); use it only for a single container, not for row-by-row expansion in a list.

### Motion Patterns

The table below defines reusable motion patterns and their parameters. Which screens use each pattern is specified by [Interaction Guidelines · Motion Placement](UX_GUIDELINES.md#motion-placement).

| Pattern | Parameters | Reduced motion |
| --- | --- | --- |
| **Overlay enter/exit** | Dialog uses `DialogEntrance::FadeSlide`, with `motion.normal` + `easing_enter` and `distance_short` on entry, and `motion.fast` on exit. | Immediate |
| **Status color transition** | Selected background, switch track, enabled → disabled: mix factor `motion.normal` + `easing_move` | Immediate |
| **Sliding indicator** | SegmentedControl and Underline Tab move horizontally with `spring_move` for equal-width items. Unequal item sizes switch immediately. `AppSidebar` navigation selection switches immediately. | Position switches immediately |
| **Content swap** (action area stays put) | Old content fades out with `motion.fast` and moves `distance_medium` in the direction; new content fades in from the opposite `distance_medium` with `motion.normal` + `easing_enter`; container height `motion.emphasis` + `easing_move`; the bottom action row does not animate. Entering a detail moves in from the left, going back from the right; switching between sibling tabs only cross-fades. | `motion.fast` cross-fade, height immediate |
| **Route Content Swap** | Sibling routes fade in from 0.85 to 1 with `motion.fast` + `easing_enter`. Hierarchical navigation enters from `distance_medium` to the right on drill-down and to the left on return, with `motion.normal` + `easing_enter`. Any outgoing fade uses `motion.fast` + `easing_exit`. Only the content region moves. | Fade only, capped at `motion.fast` |
| **Expand / collapse** | Chevron rotates 0° ↔ 90° with `motion.normal` + `easing_move`. For a single expandable container, opacity uses `motion.normal` and height uses `motion.emphasis`. File tree children appear and disappear immediately. | Rotation and height immediate. Any content fade is capped at `motion.fast`. |
| **Shared element** | Animate the same item between its source and destination `Bounds` with `motion.slow` + `easing_move` within a view or when a thumbnail opens in the same-window MediaViewer. Use the thumbnail's measured window bounds. Surrounding content cross-fades with `motion.fast` and the scrim fades in alongside the move. If a source or destination is unavailable or off screen, use a `motion.fast` fade. | `motion.fast` cross-fade, bounds immediate |
| **Right-side Sheet** | `OverlayPanel` combines a `distance_medium` slide from the right and a fade. Enter with `motion.normal` + `easing_enter`, exit with `motion.fast` + `easing_exit`. Keep the panel content visible through exit. A new Sheet on the same side replaces the previous one. | Show and hide immediately |
| **Rolling Number** | Use fixed-height, clipped monospace digit slots. Odometer rolls changed digits by one line in the direction of the numeric change with `motion.normal` + `easing_move`. Keep separators and units stationary. PopIn fades in a discrete count with a vertical offset of up to `distance_short` using `motion.fast` + `easing_enter`. | Show the final formatted number immediately |
| **Multi-state button** | Idle → running → done / failed on the same button. Width `motion.emphasis` + `easing_move`; label fades `motion.fast`; running shows a 14 px ring progress; done shows a check, holds `motion.confirm_hold`, then resets; clicking again while running cancels. | Width and content replaced immediately |
| **Segmented progress** | N equal-width segments, height 4, gap 2, radius 2; completed segments `accent.default`, not-started `state.pressed`, the current segment filled by actual progress, value approaching with `spring_move`; stage name `Caption`, count `Metadata`; failed segment `status.danger` with the next step below. | Immediate |
| **Hold to confirm** | While held, a fill layer spreads from left to right with `motion.hold`, linear; releasing early rolls back to 0 with `spring_control`; on completion the button becomes a check for `motion.confirm_hold` and triggers the action; Space / Enter held down is equivalent; Esc, losing focus, or the window losing focus counts as release. No scaling, no shaking. | No fill animation; holding for the full `motion.hold` completes directly; progress shown as a text percentage |
| **Icon confirmation** | Actions whose result is invisible, such as copy, export, save: the icon shrinks to 0.6 with `motion.fast` and fades out; the check icon scales up from 0.6 and fades in; holds `motion.confirm_hold` then swaps back. | Icons replaced directly |
| **Text State Swap** | Keep the text slot anchored. Fade out the old label with `motion.fast` + `easing_exit` and fade in the new one from a 2 px vertical offset with `motion.fast` + `easing_enter`. | Replace the text immediately |
| **Tactile icon press** | Remove the `Elevation::Control` shadow immediately. The emphasized button's SVG icon scales to 0.94 on press and returns to 1 with `motion.fast` + `easing_enter` on release. The button keeps its size. | Keep the immediate shadow change and the original icon size |
| **Input Rejection Shake** | On explicit rejection, show the `status.danger` field stroke and error text. Run one horizontal keyframe sequence (0 → −6 → 5 → −3 → 0 px) over `motion.emphasis` × 1.5, capped at `motion.slow`. Error text is the primary channel. | Static field error, with no shake |
| **First reveal** | On Home's first paint of the session, blocks fade in from below by `distance_medium` with `motion.normal` + `easing_enter`. Browse pages can reuse the stagger on first load and top-level category changes. Use `distance_short` with `easing_enter` for the first eight visible items (`stagger_max_items`). Use `stagger_step` between items and cap the per-item `motion.normal` duration at 300 ms minus the last item's delay. Remaining items and hit targets are available immediately. Skip the browse stagger on live search, scrolling, pagination and entry with route displacement. | Show all content immediately |
| **Viewport Focus** | Pan and zoom together with `motion.normal` + `easing_move`. Direct canvas input cancels the move immediately. When the view reaches a specific target node, highlight it once with `accent_glow()`. | Apply the target viewport and a static target highlight immediately |
| **Container height** | Transition only the Composer container or a single form error row with `motion.emphasis` + `easing_move`. For an error row, opacity changes first, then height. | Height immediate. Any error text fade is capped at `motion.fast`. |
| **Message entrance** | A newly appended message fades in from `distance_short` below with `motion.fast` + `easing_enter`. Keep the same animation identity during streaming. | Show the message immediately |
| **Loading and thinking** | Spinner 16 / 24 rotating at constant speed; AI thinking three-dot pulse with a 1200 ms period; removed immediately when the task ends; stops when the window loses focus. | Static icon + text |
| **Active connection** | An 8 px `accent.glow` stroke along the same path under active connections, static; when a run starts, a bright dot travels once along the connection, `motion.emphasis`, not looping. | No bright dot, glow kept |
| **Theme switch** | Takes effect immediately when switching palette, style, or appearance; no whole-window cross-fade (redrawing two snapshots of the whole window is neither feasible nor necessary). | Immediate |
| **Generation reveal (Clip Reveal)** | When the result is ready, fade the placeholder out with `motion.fast`. Fade in the result and expand its top-anchored clip from 92% to 100% height with `motion.slow` + `easing_enter`. Add one brief `accent_glow()` when the result is visible. | `motion.fast` cross-fade with the final clip and no glow |
| **Compare slider reset** | Dragging follows the pointer immediately. Reset and the 0%, 50% and 100% split presets settle with `spring_control`. | Set the split position immediately |
| **Mini Player Presence** | The background audio mini player slides up from `distance_medium` and fades in with `motion.normal` + `easing_enter`. It slides down and fades out with `motion.fast` + `easing_exit`. | Show and hide immediately |
| **Waveform playhead** | Interpolate playback position updates linearly over `motion.fast` during active playback. Seek immediately and stop requesting animation frames when paused, ended or unfocused. | Show each reported or sought position immediately |
| **Celebration** | See [Celebration](#celebration). | Only the glow opacity is kept |

The command palette and Quick Open open immediately and retain their existing `motion.fast` dismissal fade.

Rejected patterns include press rebound with element scaling, 3D tilt, magnetic buttons, custom cursors, smooth-scroll hijacking, floating back-to-top buttons, scroll-triggered reveals, flowing dashed lines and breathing glows when idle, touch-gesture-style controls (swipe to confirm, pull to refresh, radial menus), fullscreen confetti and sound effects.
The reasons are that they violate "motion explains change" or "zero frames when idle", or require element transforms that do not exist in GPUI.

## Decided

| # | Question | Decision | Landing |
| --- | --- | --- | --- |
| 1 | Button cursor | Buttons, menu items, selectable rows, and cards use the arrow; only links and link-like text use the pointing hand (`crates/AGENTS.md`) | Remove the `clickable` pointing-hand cursor in `crates/ui/src/design.rs`; `ui_snapshot`'s `hover-primary-button` report changes from `PointingHand` to `Arrow` |
| 4 | Dark inactive connections | Do not change palette values; draw inactive input connections with `canvas.edge` at full strength in both modes; draw prompt and sequence connections thinner and quieter; dim connections gradually with the number of cards their source feeds, faster when they start at a reference card, and with their length; keep an input connection from a card that feeds only one other card at full strength; halve the strength of inactive connections when a selection, lit card, edge highlight or drag preview is active | `library/node-graph/src/render.rs` (`resting_edge_stroke`, `DIMMED_EDGE_OPACITY`), `crates/ui/src/canvas/nodes/semantic.rs` (`edge_dimming`), [Screen Goals · Canvas](SCREENS.md#canvas-the-canvas-area-in-workspace) |
| 8 | Delete confirmation | Undoable deletions (nodes, assets, conversations) use hold to confirm + undo Toast; non-undoable deletions use AlertDialog | [HoldToConfirmButton](COMPONENTS.md#holdtoconfirmbutton), [Common Patterns · Undo and Redo](PATTERNS.md#undo-and-redo); the hold-to-confirm label states the object and scope like AlertDialog (`crates/ui/AGENTS.md`) |
| 11 | Theme reading in app code | The app and shared components read only `AppTheme`; `cx.theme()` is read only inside Kit components | Revise rule 4 of the component design rules in `crates/AGENTS.md` during implementation as a separate phase-three task; new code already follows this decision |
| 12 | Minimum window size | 960 × 700 | Implemented in `crates/ui/src/ui.rs` and `shell/menu_and_window.rs`; [Page Layout · Minimum Size](LAYOUT.md#minimum-size) uses this as the lower bound, and heights 700–759 follow the Short rules |
| 13 | In-app video playback | Fully implemented in the app: cover frame, hover preview frame, viewer, and in-canvas playback | [Media Presentation · Video](MEDIA.md#video); backend see #19 |
| 14 | In-app audio playback | Fully implemented in the app: waveform, mini player, and continued playback after switching pages | [Media Presentation · Audio](MEDIA.md#audio); backend see #19 |
| 15 | Particle-tier celebration | Allowed, only for the first project and the first successful generation | [Celebration](#celebration); other milestones use only the glow tier |
| 16 | `Hero` typography role | Accept 40/48 600 | [Typography](#typography); at most one place per E3 screen, not on the same screen as `Display` |
| 17 | Multiple windows | Single main window; the media viewer is an in-window overlay | [Common Patterns · Multiple Windows](PATTERNS.md#multiple-windows) |
| 18 | Central entry for background tasks | Status bar "任务" (Tasks) entry + task Popover; no notification center | [Common Patterns · Long Tasks and Queues](PATTERNS.md#long-tasks-and-queues), [TaskCenter](COMPONENTS.md#taskcenter) |
| 19 | Audio/video decoding and playback backend | Platform-native media stacks behind a unified Openflow playback interface: AVFoundation on macOS, GStreamer on Linux, Media Foundation on Windows; FFmpeg only for processing, not playback | [Media Presentation · Playback Backends](MEDIA.md#playback-backends) |

## Open Questions

The following choices would change the current appearance or behavior and are confirmed by the product owner. This document and related documents are written according to the "Recommendation" column. Numbering is preserved; decided items move to the previous section.

| # | Question | Options | Recommendation |
| --- | --- | --- | --- |
| 2 | Disabled button appearance | A. Remove the extra 45% opacity layered on by the shared layer and use only Kit's disabled style (primary background drops to 15%, text `muted_foreground` 50%, `gpui-component-0.12.0/src/button/button.rs:1396-1420`); B. Keep the overall 45% opacity | A. The two currently stack (`crates/ui/src/design.rs:38`), and in dark mode a disabled primary button is almost invisible |
| 3 | Category colors | A. Add six fixed-hue category colors for node and asset types; B. Stay fully neutral | A. Canvas type readability and color hierarchy depend on it |
| 5 | New typography roles `Display` 32/40 and `Body` 13/21 | Accept / Do not accept | Accept |
| 6 | Dialog radius `radius.overlay` 10 / 16, card `radius.card` 8 / 14 | Accept / Keep `radius.lg` 6 / 14 | Accept; under Precision, a 392-wide dialog and a 28-high button both with radius 6 lack hierarchy |
| 7 | In-app "reduce motion" switch | A. The appearance page offers "Follow system / On / Off", calling `set_reduce_motion_preference` (`gpui-base-0.12.0/src/reduce_motion.rs:111`); B. Follow system only | A |
| 9 | Dialog vertical position | A. The top edge of all Dialog / AlertDialog sits at 15% of viewport height (minimum 48); B. All vertically centered; C. Keep Kit's default 10% | A |
| 10 | Sidebar collapse form | A. Collapse to a 52-wide icon rail; B. Hide completely | A |
