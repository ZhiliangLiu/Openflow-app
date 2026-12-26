# Openflow Icons and Illustrations

This document specifies icon sources, style, sizes, color and state, usage, the concept-to-icon mapping, type and status icons, icon motion, the process for adding icons, and brand mark usage, plus the scenarios, style, sizes, and prohibitions for illustrations (generated graphics). Expressiveness tiers are in [Design Language · Expressiveness Tiers](DESIGN_LANGUAGE.md#expressiveness-tiers), component interfaces in [Component Interfaces](COMPONENTS.md), and scenario lookup in [the design documentation index](README.md).

## Icon Sources and Rendering

| Item | Current state | Basis |
| --- | --- | --- |
| Icon set | Lucide, packaged through gpui-kit. The Kit default set has 106 icons (`gpui-kit-assets-0.12.0/default-icons.txt`); the full Lucide set of 1830 ships with the package (`assets/icons/`), license ISC (`LICENSE-LUCIDE`) | — |
| Extra icons | Icons used beyond the default set are listed in `ExtraIcons` of the `icon_assets!` macro and compiled into the app | `crates/ui/src/assets.rs:8-57` |
| Lookup order | Brand mark PNG → `ExtraIcons` → Kit default set | `assets.rs:84-93` |
| Reference | `IconName::Xxx`, `Icon::new(...)`; Kit sizes XSmall 12, Small 14, Medium 16, Large 24 | `gpui-component-0.12.0/src/icon.rs:261-265` |
| Rendering | `svg()` rasterizes the SVG into a **monochrome mask** and colors it with the element's `text_color` | `gpui-pre-0.3.15/src/elements/svg.rs:178-220`; `window.rs:5383` `MonochromeSprite` |
| Transforms | `Icon::rotate`, `Icon::transform`, for rotation, scaling, and timed transforms | `icon.rs:221`, `:233`; `svg.rs:69` |
| Brand marks | PNG, five steps 24 / 32 / 48 / 64 / 128, light and dark sets, chosen by display size and scale factor | `assets.rs:36-79`, `logo_mark_path` `:106`, `logo_mark` `:124` |

Consequence: icons can only be monochrome, and color is decided entirely by theme tokens; colors and gradients inside the SVG file have no effect. Multicolor graphics either layer several monochrome `svg()` calls, or are displayed with `img()` (color fixed in the file, not following the theme, `window.rs:5466` `PolychromeSprite`), or are drawn in code with `paint_path`.

## Style

| Item | Rule |
| --- | --- |
| Icon set | Lucide only; no other icon sets mixed in, no emoji as icons |
| Form | Stroked, not filled; `fill="none"`, `stroke="currentColor"` |
| Stroke width | 2 px on a 24 grid (Lucide original), scaled proportionally by size: 12 → 1 px, 16 → 1.33 px, 18 → 1.5 px |
| Caps and joins | Round caps, round joins (`stroke-linecap="round"`, `stroke-linejoin="round"`) |
| Grid and padding | 24 × 24 view box, content within the 2–22 live area; circular subjects 20 diameter, square subjects 18 |
| Optical size | At render sizes ≥ 24 the stroke looks too heavy: page-level 32 icons use a dedicated copy with stroke width 1.5 (see [Adding Icons](#adding-icons)), giving a rendered stroke of about 2 px |
| Pixel alignment | Prefer 12, 16, 24 (integer or half ratios of the 24 grid); 14 and 18 are used where the Size table specifies (`DESIGN_SPEC.md` `*/icon` 12/14/16/18). 2× screens need no extra handling; on 1× screens 14 and 18 may show half-pixel edges, which is acceptable |
| Selected state | No filled variant: Lucide has no complete filled icon set, so selection is expressed with color and background |

## Sizes and Spacing

| Scenario | Size | Icon-text gap | Alignment |
| --- | ---: | ---: | --- |
| Menu item | 14 | 8 | Icon column 14 wide, aligned across the group |
| Button (sm / md) | 14 / 16 | 6 | Icon first; "dropdown" chevron after, 12 |
| Toolbar icon button | 16 | — | Square button, side = button height |
| Sidebar nav item | 16 | 10 | Icon column 16 wide, status dot inside the icon column |
| Collapsed icon rail | 18 | — | Horizontally centered in the 52-wide rail |
| Tab | 14 | 6 | — |
| List row, file tree | 14 (Small) / 16 (Medium) | 8 | Icon column width fixed |
| Table status column | 12 | 6 | — |
| Toast, InlineAlert status icon | 16 | 10 | Centered with the first line of text |
| Empty state (page-level) | 32, placed in a 64 circular `accent.subtle` container | — | — |
| In-region empty state | 16 | 8 | On the same line as the description |
| Canvas node header | 14, category color | 6 | — |
| Asset type badge | 12, on a 20 × 20 `radius.xs` neutral background | — | Bottom left of the card image area, 6 from the edge |
| Status dot | 6 / 8 (not an icon) | 6 | — |

- Icons and text are vertically centered within the line box, not baseline-aligned; no per-icon optical offsets.
- Icons in the same control group share a size; only one icon size appears per row.

## Color and State

| State | Color |
| --- | --- |
| Default (alongside text) | Same color as the adjacent text |
| Default (standalone Ghost icon button) | `text.secondary` |
| Hover | `text.primary` (background change in [Interaction Guidelines · Interaction States](UX_GUIDELINES.md#interaction-states)) |
| Pressed | `text.primary` |
| Selected / current | `accent.text` |
| Disabled | Kit disabled style (`muted_foreground`) |
| Dangerous actions | `status.danger` (only in the "Delete" menu item and Danger buttons) |
| Inside primary buttons | Primary button foreground color |
| Status icons | The corresponding `status.*` |

Category colors are used only for icons that indicate **content type**: canvas node headers, type icons in the add-node menu, asset type badges, generation result source marks, and type icons on home quick-start cards. Icons in navigation, menu commands, toolbars, and the file tree do not use category colors.

## Usage

| Form | When | Rule |
| --- | --- | --- |
| Icon only | Toolbars, floating toolbars, row-end actions, frequent commands where space is tight | Must have an accessible name and Tooltip (the Tooltip states name and shortcut); the icon must be the standard metaphor from the table below |
| Icon + text | Nav items, primary buttons, menu items, Tabs | Text is the subject, the icon aids recognition; a group either all has icons or none ([Design Language · Icons](DESIGN_LANGUAGE.md#icons)) |
| Text only | Dialog buttons, form actions, confirmations, links | Dialog footer buttons have no icons |

## Concepts and Icons

One concept maps to exactly one icon, consistently across the app. The "Current mismatch" column marks usages that differ from the target; phase three unifies them.

| Concept | Icon | Current mismatch |
| --- | --- | --- |
| Home | `House` | — |
| Projects | `Folder` | — |
| Folder (file tree, assets) | `Folder` / `FolderOpen` when expanded | — |
| Canvas | `Workflow` | — |
| Document | `FileText` | — |
| Asset library, asset collection | `Images` | The settings "媒体模型" (Media models) section also uses `Images` (`shell/root.rs:86`); change to `Clapperboard` |
| Image (type) | `Image` | — |
| Video (type) | `Film` | Currently uses `Play` (`home/assets.rs:169`, `canvas/nodes.rs:30`), which conflicts with the "play / run" action |
| Audio (type) | `AudioLines` | Currently uses `Mic` (`home/assets.rs:170`, `canvas/nodes.rs:31`); `Mic` means voice input only |
| 3D / scene | `Box` | — |
| Group | `Frame` | — |
| Auto arrange | `LayoutGrid` | — |
| Snap to grid | `Magnet` | — |
| AI assistant | `Bot` | — |
| Model (text model, model selector, LLM node) | `Cpu` | The settings "文本模型" (Text models) section (`shell/root.rs:85`) and LLM nodes (`canvas/nodes.rs:28`) use `Bot`, confusing them with the AI assistant |
| Permission: approve for me | `ShieldCheck` | — |
| Permission: full access | `ShieldAlert` | — |
| Generate | `Sparkles` | — |
| Thinking | `Brain` | — |
| Plugins | `Puzzle` | — |
| Connector / disconnect | `Plug` / `Unplug` | — |
| Settings / general settings | `Settings` / `Settings2` | — |
| Run, play | `Play` | — |
| Stop | `Square` | — |
| Pause | `Pause` | — |
| Compare (media comparison handle) | `ChevronsLeftRight` | — |
| New / add | `Plus` | — |
| Delete | `Trash` | Node cards use `Delete` (`canvas/node_card.rs:403`); Lucide's `delete` is a backspace-key shape |
| Close, remove | `Close` | `workspace/workspace.rs:782`, `:880` use `X` |
| More | `Ellipsis` | — |
| Search | `Search` | — |
| Undo / redo | `Undo2` / `Redo2` | — |
| Paste | `ClipboardPaste` | — |
| Select all | `SquareDashedMousePointer` | — |
| Retry, refresh | `RefreshCw` | — |
| History, past conversations | `Clock` | — |
| Back / Forward | `ChevronLeft` / `ChevronRight` | — |
| Fork conversation | `GitFork` | — |
| Copy | `Copy`, `Check` after confirmation | — |
| Selection (selected / unselected) | `CircleCheck` / `Circle` | — |
| Indeterminate / minus | `Minus` | — |
| Attachment | `Paperclip` | — |
| Preview | `Eye` | — |
| Full screen / restore dialog | `Maximize` / `Minimize` | — |
| Share | `Share2` | — |
| Show in Finder | `FolderOpen` | — |
| Terminal, developer | `SquareTerminal` | — |
| Logs | `Logs` | — |
| Sidebar | `PanelLeft` | — |
| Focus region | `Focus` | — |
| Appearance | `Palette` | — |
| Personalization | `UserPen` | — |
| About | `Info` | — |

The concept-to-icon mapping is centralized in one module (**NEW** `crate::design::icons`, [Component Interfaces](COMPONENTS.md#concepticon)), replacing the scattered `asset_type_icon` (`home/assets.rs:165`), `NodeKind::icon` (`canvas/nodes.rs:25`), and `SettingsSection::icon` (`shell/root.rs:82`).

## Type, File, and Status Icons

| Type (`crates/app/src/contracts.rs:2023-2030`) | Icon | Category color |
| --- | --- | --- |
| `Directory` | `Folder` | None |
| `Image` | `Image` | `Image` |
| `Video` | `Film` | `Video` |
| `Audio` | `AudioLines` | `Audio` |
| `Document` | `FileText` | `Text` |
| `Model3d` | `Box` | None |
| `Other` | `File` | None |

- Extension badge: files that cannot be previewed show their extension next to the type icon, `Metadata` uppercase, `surface.sunken` background, height 16, see [Media Presentation · Error States](MEDIA.md#error-states).

| State | Icon | Color |
| --- | --- | --- |
| Success | `CircleCheck` | `status.success` |
| Warning, expired, interrupted | `TriangleAlert` | `status.warning` |
| Error, failed | `CircleAlert` | `status.danger` |
| Info | `Info` | `status.info` |
| Cancelled | `Ban` | `text.muted` |
| In progress | `LoaderCircle` (spinning) | `text.secondary` |

Status icons must have text or a Tooltip beside them; color is not the only information channel.

## Icon Motion

| Motion | Implementation | Reduced motion |
| --- | --- | --- |
| chevron expand | `Icon::rotate` 0 → 90°, `motion.normal` | Immediate |
| Loading | `LoaderCircle` rotating at constant speed, 800 ms period; removed as soon as the task ends | Static icon + text |
| Icon confirmation (copy → check) | Old icon shrinks to 0.6 and fades out; new icon scales up from 0.6 and fades in (timed transform in `svg.rs:69`); [Design Language · Motion Patterns](DESIGN_LANGUAGE.md#motion-patterns) | Direct replacement |
| State switch (play ↔ pause, expand ↔ collapse) | The two icons cross-fade, `motion.fast` | Direct replacement |

No path morphing (one icon's strokes becoming another icon): GPUI's SVG is a pre-rasterized mask, and paths cannot be interpolated.

## Adding Icons

1. First look in the full Lucide set (`gpui-kit-assets-0.12.0/assets/icons/`) by concept; when found, add the name to `ExtraIcons` (`crates/ui/src/assets.rs:8-57`) in alphabetical order.
2. Check [Concepts and Icons](#concepts-and-icons) first: existing concepts must not pick another icon; add new concepts to that table.
3. Only draw your own when Lucide has none: 24 × 24 view box, 2 px stroke, round caps and joins, `fill="none"`, `stroke="currentColor"`, content in the 2–22 live area; compare visual weight side by side with adjacent Lucide icons.
4. Name custom files in kebab-case (`node-bypass.svg`), place them in `resources/icons/ui/`, and add a lookup entry in `AppAssets::load` (`assets.rs:84-93`); the license travels with the project.
5. Cleanup: keep only `path`, `circle`, `rect`, `line`, `polyline`; remove `id`, `class`, `style`, `transform`, editor metadata, embedded bitmaps, and color values; keep coordinates to at most two decimal places.
6. Large-size copies: when a 32 icon for empty states is needed, append the `-lg` suffix (`sparkles-lg.svg`) and change the stroke width to 1.5, leaving everything else unchanged; reference it through `Icon::path` (`icon.rs:175`).

## Brand Marks

| Item | Rule |
| --- | --- |
| Placement | Sidebar brand row, welcome page, About brand card, AI assistant identity, app icon; never in toolbars, menus, or Dialogs |
| Files | Use only `logo_mark` (`assets.rs:124`), chosen by display size and scale factor; dark mode automatically uses the dark version |
| Minimum size | 16 |
| Clear space | At least 25% of the mark size on all sides |
| Prohibited | Recoloring, stretching, adding shadows or strokes, placing on backgrounds busier than `hero_wash()`, combining with text into a new wordmark |
| Third-party marks | Model provider and connector marks display in their original colors, 16 or 20, on a neutral background; never side by side with the Openflow mark |

## Illustrations

Openflow's illustrations combine **generated graphics** (`GenerativeArt`, drawn in code from a seed and theme tokens; [Design Language · Generative Art](DESIGN_LANGUAGE.md#generative-art)) with a tightly bounded set of **theme-paired curated studio art** assets in `resources/art/` (paired light and dark architectural still-life JPEGs, total budget ≤ 1 MiB enforced by unit test, layered over `GenerativeArt` as the instant decode fallback for covers, page-level empty states, and the Welcome hero). No uncurated bitmaps, no figurative characters or mascots, and no multicolor SVGs.

### Illustration Approaches

| Approach | Changes with theme | Light/dark | GPUI feasibility | Conclusion |
| --- | --- | --- | --- | --- |
| Uncurated bitmap / mascot | No | Single-mode | `img()` | Not used |
| Multicolor SVG file | No, color is fixed in the file | Requires two file sets | `img()` displays it as a color bitmap (`window.rs:5466`) | Not used |
| Layered monochrome SVG | Yes, each layer takes one token color | Yes | Multiple `svg()` stacked, each with its own `text_color` | Only for small compositions such as the 32 icon container |
| Generated in code (`GenerativeArt`) | Yes | Yes | `canvas()` + `PathBuilder` + `paint_path` accepting gradients (`path_builder.rs:185`, `:196`; `window.rs:5252`) | Adopted (dynamic seeds, generation frames, instant fallback) |
| Curated studio art (`resources/art/`) | Paired Light/Dark | Two pre-sized JPEG sets | `img()` cached by stable asset path; `GenerativeArt` fallback on covers, page-level empty states, and the Welcome hero | Adopted for E1/E3 hero, cover, empty states, and AI sidebar banner (≤ 1 MiB total) |

### Style

| Item | Rule |
| --- | --- |
| Subject | Abstract: one large disk, one or two ribbons, a small patch of dots; no concrete objects, people, or UI screenshots |
| Color | Hue pair of `cover_gradient(seed)` + one `category()` color at 18%–35% opacity, layered on a neutral background or `surface.sunken`; all evaluated from tokens, changing with palette and appearance |
| Gradients | At most one two-color linear gradient per shape; no radial gradients (GPUI has none, `color.rs:745-750`) |
| Lines | Optionally one outline: 1.5 px, `text.primary` 12% opacity |
| Texture | Only dots; no noise, grain, or blur |
| Detail | 3–5 shapes; no detail smaller than 4% of the composition width |
| Composition | Subject biased toward the rule of thirds, 30%–40% negative space; not centered or symmetric; no text |
| Motion | Static; does not move when idle |
| Tone | **NEW** `ArtTone::{Vivid, Soft, Muted}`: Vivid (E3) takes the upper opacity bound; Soft (E1) takes the lower bound; Muted (full-page error) drops category colors and uses only `text.muted` hues |

### Placement and Sizes

| Scenario | Tone | Size | Example |
| --- | --- | --- | --- |
| Welcome page, first step of first run | Curated studio art over Vivid fallback | Uncropped `4:3` beside the left-aligned content; a smaller side card beside the content under Compact | `welcome` |
| Empty project canvas | Vivid | 240 × 180 | Empty canvas after creating a project |
| Page-level empty state (E1 and above) | Curated studio art over Soft fallback | 240 × 180 (`4:3` frame) | Empty asset library, empty project list, empty canvas |
| Project cover | Curated studio art over Soft fallback | 4:3 card cover | Project card CoverArt |
| Generation queue placeholder | Soft, then down to 50% opacity | Generation frame | [Media Presentation · AI Generation States](MEDIA.md#ai-generation-states) |
| Full-page error | Muted | 120 × 90 | Project cannot open, plugin unavailable in this build |
| About brand card | — | — | BrandBackdrop + brand mark, no generated graphics on top |
| Celebration | — | — | Particles, not an illustration ([Design Language · Celebration](DESIGN_LANGUAGE.md#celebration)) |

### Where Not To Use

E0 surfaces (settings pages, Dialog, menus, forms, tables, logs, command palette); Toast and InlineAlert; in-region empty states (icons only); in the AI conversation stream; in the same grid as real media where it would be more prominent than real thumbnails; on top of user content.

### Quantity per Screen

At most one illustration per screen; illustrations count toward the expressive element budget ([Design Language · Expressiveness Tiers](DESIGN_LANGUAGE.md#expressiveness-tiers)).

### Good and Bad Examples

| Do | Don't |
| --- | --- |
| Empty asset library: Soft generated graphic + "把图片、视频、音频拖到这里" (Drag images, videos, and audio here) + "导入…" (Import…) | Putting an illustration in an empty "Connectors" settings list (E0, use a 32 icon) |
| Welcome page: uncropped 4:3 studio arch beside the Hero title and primary action | The AI assistant empty state showing both BrandBackdrop and a generated graphic |
| Project without a cover: CoverArt generated graphic + first character of the project name | Adding an illustration to a failure Toast |
| Project cannot open: Muted generated graphic + cause + "重新定位…" (Relocate…) | Using mascots or character illustrations to express emotion |
| The same project's generated graphic is identical everywhere (card, Continue creating, recent opened) (same seed) | Queue placeholders in the asset grid being more vivid than the real images next to them |
