# `theme`

> Priority: P1 · Responsible agent: unassigned · Type: library (visual infrastructure) · Location: `library/theme/`

## Responsibilities

`theme` is the single source of appearance for the desktop interface. `ui`, [node-graph](node-graph.md), [rich-text](rich-text.md) and later standalone windows all take their values from it and do not define their own colors, corner radii or shadows.

- **Visual style (style)**: `StyleTheme::Precision` and `StyleTheme::Tactile`, each providing a set of `StyleTokens`: corner radii, borders, spacing, density, font sizes, shadows, top inner highlight, background blur and canvas grid. A style holds no color values.
- **Palette (palette)**: `ColorPalette` is expressed only with semantic color tokens `ColorTokens`, and each set provides both Light and Dark. Three built-in sets: Graphite, Paper and Tide; external palettes can be loaded from JSON or TOML.
- **Appearance (appearance)**: `AppearanceMode::{System, Light, Dark}`, resolved together with the system appearance into `ResolvedMode::{Light, Dark}`.
- **Composition**: `(StyleTokens, ColorPalette, ResolvedMode)` composes an immutable `AppTheme`, mounted as GPUI global state.
- **Preference**: the serializable `ThemePreference`, saved by `ui` through `app`.
- **Component library bridge**: project `AppTheme` onto the GPUI Kit `Theme`, so standard components agree with the self-drawn canvas, conversation and document controls.
- **Design file alignment**: Figma variable names correspond one to one with token field names (see [Token naming](#token-naming)).

Any style can be combined with any palette and any appearance mode, giving 2 × 3 × 2 = 12 built-in combinations. The two styles share one layout skeleton: switching styles only changes token values and never changes the element structure of components.

## master status (not migrated, redesigned)

`master` has no theme module; appearance is driven by Element Plus CSS variables and a few settings items. This module inherits only the semantics of those settings items; the token system is redesigned.

| Path and symbol | Behavior | Keep | Discard |
|---|---|---|---|
| `defaultUiSettings`, `uiSettings` in `apps/web/src/stores/settings.ts` (around lines 49–58) | `ui.theme` takes `"light"`, `"dark"` or `"system"`, and other values fall back to `"dark"`; `ui.primaryColor` must match `#rrggbb`, otherwise it falls back to `#409eff`; `ui.radius` is clamped to 0–16, default 8; `ui.fontScale` is clamped to 85–125, default 100 | `ui.theme` → `appearance`, defaulting to `Dark`; `ui.primaryColor` → accent override; `ui.fontScale` applied by `ui` to the rem base | `ui.radius`: the corner radius is decided by the style and no single-value override is provided anymore; `ui.mobileScale`: mobile is not migrated |
| `registerAppearance` in `apps/web/src/lib/appearance.ts` | `system` follows `prefers-color-scheme` and listens for changes; the light and dark tints of the accent color are derived by mixing with `#141414` (dark) or `#fff` (light) via `color-mix`; the background and text colors are synced to the host window | Re-resolve when the system appearance changes; when overriding the accent color, derive `accent/hover`, `accent/subtle`, `accent/text` | Element Plus variable names, Electrobun host messages |
| `canvasEdgeColorMode`, `canvasEdgeColor` in `apps/web/src/stores/settings.ts` (around lines 86–87) | Edge coloring takes `"theme"` (default), `"none"` or `"custom"`; a custom color must be `#rrggbb` | The semantics are implemented by `ui` and the canvas view: `"theme"` uses `canvas/edge` and `canvas/edge_active` | None |
| `apps/web/src/main.ts` line 18 | Switches the `dark` class according to the system appearance at startup | Resolve `ResolvedMode` before the first frame to avoid flicker | DOM class names |
| `apps/web/src/pages/workspace/panels/document/theme.ts` | Light-theme wrapper for the dockview panel | None | Everything: panels are drawn by GPUI |

Reading and writing legacy settings keys belongs to `ui`, see [Requirements for other modules](#requirements-for-other-modules).

## Boundaries (what this module does not do)

- Does not read or write the settings file and does not know the keys of `settings.json`; `ui` reads legacy keys and constructs `ThemePreference`, saved through `app`.
- Does not read the file system: external palettes are passed in as bytes or strings, and file discovery and reading are done by `ui` through `app`.
- Does not draw any control and provides no components. Components come from GPUI Kit or the control packages, which only read `AppTheme`.
- Does not manage font loading, localized text or icons.
- Contains no Openflow names, data formats or product concepts, conforming to rule 6 of the [`library/` rules](../../migration/AGENTS.md#workspace-layout-and-dependency-rules).

## Allowed dependencies

Internal: none. `library/node-graph` and `library/rich-text` depend on this package (dependencies between `library/` packages are not subject to rule 6).

| Purpose | Choice | Notes |
|---|---|---|
| GPUI and component library | The GPUI Kit from the same source as [ui](ui.md); GPUI types are re-exported through it | `Hsla`, `Pixels` and `Global` and the Kit's `Theme` and `ThemeMode` all come from the same source, with no separate `gpui` dependency |
| Serialization | `serde` | `ThemePreference` |
| External palette parsing | `serde_json`, `toml` | Only for `ThemeRegistry::load_palette` |
| Error derivation | `thiserror` | The `std::error::Error` implementation for `PaletteError` |
| Logging | `tracing` | See [Design](#logging-and-cross-cutting-requirements) |

## Design

### Three-layer model

```mermaid
flowchart LR
  P[ThemePreference] -->|style| S[StyleTokens]
  P -->|palette| C[ColorPalette]
  P -->|appearance + system appearance| M[ResolvedMode]
  C --> CT[ColorTokens light/dark]
  S --> T[AppTheme]
  CT --> T
  M --> T
  T --> G[GPUI Global]
  T --> K[GPUI Kit Theme]
```

The three layers do not reference each other: `StyleTokens` holds no colors, and `ColorTokens` holds no geometry or shadow parameters. The **parameters** of shadows and highlights (blur, offset, spread) belong to the style, while the **colors** (`effect/shadow`, `effect/highlight`) belong to the palette, so any palette can be applied to both styles.

`AppTheme` is immutable after construction. When the preference or the system appearance changes, `ui` uses `AppTheme::resolve` to produce new values, replaces the global state wholesale and refreshes the Kit theme, then asks windows to redraw. Resolution only does table lookups and a little color arithmetic, allocates no large objects, and can run on the UI thread.

### Two visual styles

The two styles share one layout skeleton and differ only in token values:

- **Precision (precise flat)**: flat surfaces with no gaps between panels, hierarchy created by 1px dividers and thin borders; corner radii 4–6px; only overlays carry shadows; controls are dense, and state feedback changes only the fill color.
- **Tactile (light tactile elevation)**: hard dividers are removed and sidebars, overlays and nodes appear as floating cards; corner radii 8–14px; an 8px gap between panels; depth is created by soft shadows and a 1px top inner highlight, and overlays add background blur; controls have subtle gradients and a pressed displacement.

#### Value reference

The table below corresponds one to one with the variables in the `Style` collection. `radius/full` is used for pill-shaped labels and switches; `border/divider_width` of 0 means no divider is drawn inside a panel; `border/panel_outline` is the stroke width on the non-adjacent edges of a panel (Precision panels hug the window edges and draw no outer frame); `radius/panel` is the corner radius of large panels such as the sidebar, top bar and conversation panel; `elevation/*` and `highlight/offset_y` are parameters of shadow styles.

| Figma variable (`Style`) | Rust field | Precision | Tactile |
|---|---|---|---|
| `radius/xs` | `style.radius.xs` | 2 | 6 |
| `radius/sm` | `style.radius.sm` | 4 | 8 |
| `radius/md` | `style.radius.md` | 6 | 10 |
| `radius/lg` | `style.radius.lg` | 6 | 14 |
| `radius/full` | `style.radius.full` | 999 | 999 |
| `radius/panel` | `style.radius.panel` | 0 | 14 |
| `border/width` | `style.border.width` | 1 | 1 |
| `border/divider_width` | `style.border.divider_width` | 1 | 0 |
| `border/control_width` | `style.border.control_width` | 1 | 0 |
| `border/panel_outline` | `style.border.panel_outline` | 0 | 1 |
| `space/panel_gap` | `style.space.panel_gap` | 0 | 8 |
| `space/panel_inset` | `style.space.panel_inset` | 0 | 8 |
| `space/panel_padding` | `style.space.panel_padding` | 12 | 16 |
| `space/section_gap` | `style.space.section_gap` | 12 | 16 |
| `space/control_height` | `style.space.control_height` | 28 | 32 |
| `space/control_padding_x` | `style.space.control_padding_x` | 10 | 10 |
| `space/control_gap` | `style.space.control_gap` | 6 | 8 |
| `space/node_padding` | `style.space.node_padding` | 12 | 14 |
| `space/row_height` | `style.space.row_height` | 28 | 32 |
| `font/size_sm` | `style.font.size_sm` | 12 | 12 |
| `font/size_md` | `style.font.size_md` | 14 | 14 |
| `font/size_lg` | `style.font.size_lg` | 16 | 16 |
| `elevation/panel_blur` | `style.elevation.panel_blur` | 0 | 24 |
| `elevation/panel_y` | `style.elevation.panel_y` | 0 | 8 |
| `elevation/panel_spread` | `style.elevation.panel_spread` | 0 | -4 |
| `elevation/popover_blur` | `style.elevation.popover_blur` | 16 | 40 |
| `elevation/popover_y` | `style.elevation.popover_y` | 4 | 16 |
| `elevation/popover_spread` | `style.elevation.popover_spread` | -4 | -8 |
| `elevation/node_blur` | `style.elevation.node_blur` | 0 | 12 |
| `elevation/node_y` | `style.elevation.node_y` | 0 | 4 |
| `elevation/control_blur` | `style.elevation.control_blur` | 0 | 2 |
| `elevation/control_y` | `style.elevation.control_y` | 0 | 1 |
| `highlight/offset_y` | `style.highlight.offset_y` | 0 | 1 |
| `material/backdrop_blur` | `style.material.backdrop_blur` | 0 | 24 |
| `canvas/grid_size` | `style.canvas.grid_size` | 16 | 24 |
| `canvas/grid_dot` | `style.canvas.grid_dot` | 2 | 2 |
| `canvas/edge_width` | `style.canvas.edge_width` | 1.5 | 2 |
| `canvas/edge_active_width` | `style.canvas.edge_active_width` | 2 | 2.5 |
| `canvas/edge_quiet_width` | `style.canvas.edge_quiet_width` | 1 | 1.5 |
| `canvas/edge_quiet_strength` | `style.canvas.edge_quiet_strength` | 0.75 | 0.75 |
| `canvas/edge_dimmed_strength` | `style.canvas.edge_dimmed_strength` | 0.70 | 0.70 |

#### Rule reference

| Item | Precision | Tactile |
|---|---|---|
| Borders | Panels, input fields and nodes are all 1px `border/default`; adjacent panels draw a 1px `border/default` only on the touching side and no outer frame | Panels draw 1px `border/default` on all sides (`border/panel_outline`), so card edges stay discernible when shadows are weak in dark mode; secondary buttons draw no border (`border/control_width` is 0) and panels draw no dividers |
| Shadows | Panels and nodes have no shadow; overlays use `elevation/popover` (4px offset, 16px blur) | Panels use `elevation/panel`, nodes `elevation/node`, overlays `elevation/popover` (16px offset, 40px blur) |
| Top inner highlight | None (`highlight/offset_y` is 0) | 1px `effect/highlight` along the inner top edge of panels, nodes, overlays and buttons |
| Material | Opaque surfaces | Overlay surfaces at 0.92 opacity plus `material/backdrop_blur` (24px) background blur; fall back to opaque when the GPU does not support it |
| Panel spacing and density | Panels touch (`space/panel_gap` 0), controls use size tier sm (28px high), rows 28px high, `Body` text 13/21 and secondary `Caption` text 12/18 | Panels are separated by 8px and inset 8px from the window edge, controls use size tier md (32px high), rows 32px high, `Body` text 13/21 and secondary `Caption` text 12/18 |
| Canvas pattern | 16px dot grid (`canvas/grid_size`), dots 2px (`canvas/grid_dot`), color `canvas/grid` | 24px dot grid, dots 2px, color `canvas/grid` |
| Edges | 1.5px (`canvas/edge_width`) `canvas/edge`; 1px (`canvas/edge_quiet_width`) at `canvas/edge_quiet_strength` for prompt and sequence edges; dimmed edges go down to `canvas/edge_dimmed_strength` of their strength; 2px (`canvas/edge_active_width`) `canvas/edge_active` when selected, lit or running | 2px `canvas/edge`; 1.5px for prompt and sequence edges; the same strengths; 2.5px `canvas/edge_active` when selected, lit or running |

#### Size tiers

Control sizes follow the design `Size` table in `StyleTokens::size_metrics` (`library/theme/src/style.rs`), whose tiers use GPUI Kit's `Size` (`xs`, `sm`, `md`, `lg`) names. Size tiers are independent of style; the style only decides the default tier: `sm` for Precision and `md` for Tactile. `space/control_height` and `space/row_height` equal the height of the default tier, for self-drawn controls to align with. When `ui` creates Kit components it uses `Sizable::with_size(theme.style.default_size)` and does not hard-code the tier at the call site; shared components read `StyleTokens::size_metrics` for the dimensions they draw themselves.

| Figma variable (`Size`) | xs | sm | md | lg | Kit source |
|---|---|---|---|---|---|
| `<tier>/button_height` | 20 | 28 | 32 | 32 | `Button`: Large and Medium have the same height and only differ in padding and font size |
| `<tier>/input_height` | 20 | 28 | 32 | 44 | `StyleSized::input_h` |
| `<tier>/text`, `<tier>/button_text` | 12 | 13 | 14 | 16 | `input_text_size`, `button_text_size` |
| `<tier>/button_padding_x` | 4 | 10 | 10 | 12 | `Button`'s `px_1`…`px_3` |
| `<tier>/input_padding_x` | 4 | 10 | 10 | 12 | `Size::input_px` |
| `<tier>/gap` | 4 | 6 | 8 | 8 | `Button` internal spacing |
| `<tier>/switch_width` × `switch_height` | 28 × 16 | 28 × 16 | 36 × 20 | 44 × 24 | `Switch` |
| `<tier>/checkbox` | 12 | 14 | 16 | 18 | `Checkbox` |
| `<tier>/tag_text` | 10 | 10 | 12 | 14 | `Tag` |
| `<tier>/list_row_height` | 20 | 28 | 28 | 40 | `list_size` |
| `<tier>/table_row_height` | 26 | 32 | 32 | 40 | `Size::table_row_height` |
| `<tier>/tab_height` | 20 | 28 | 32 | 36 | `TabVariant::height` (Segmented, Pill, etc.) |
| `<tier>/tab_underline_height` | 26 | 30 | 36 | 44 | `TabVariant::height` (Underline) |

The `Size` collection carries no style or palette prefix, so rebinding scripts do not touch it. Re-verify the Kit tier notes against the source files above when upgrading the Kit.

#### Control states

| State | Precision | Tactile |
|---|---|---|
| Default | Primary button fills `accent/default`; secondary button `surface/panel` with 1px `border/default` | Primary button fills `accent/default` with a subtle top-to-bottom gradient (mixing `effect/highlight` at the top), `elevation/control` and a top inner highlight; secondary button `surface/raised` with `elevation/control` |
| Hover | Primary button `accent/hover`; secondary button adds `state/hover` | Same as Precision, shadows unchanged |
| Active (pressed) | Primary button `accent/hover` with `state/pressed` | Same as Precision, without shadow and highlight, content shifted down 0.5px |
| Disabled | 0.45 opacity, no hover response | Same as Precision, also without shadow and gradient |
| Focus | 2px `border/focus` outer ring, 1px offset | 3px `border/focus` outer ring, 2px offset, corner radius follows the control |
| Selected (lists, nodes) | Fills `state/selected`, node border switches to `canvas/edge_active` | Same as Precision, node shadow is kept |

Subtle gradients, pressed displacement and translucent overlays are computed in code from `accent/*`, `surface/*`, `effect/highlight` and `material/backdrop_blur`; Figma approximates them with shadow styles.

### Palettes

Positioning of the three built-in palettes:

| id | Name | Positioning |
|---|---|---|
| `graphite` | Graphite | Zero-chroma neutral gray, for color-sensitive media previews and the canvas; surfaces and text carry no tint, and the accent is a restrained blue |
| `paper` | Paper | Warm paper feel with low glare, for long-form reading and night use; dark-mode text is off-white rather than pure white, and the accent is ochre red |
| `tide` | Tide | Cool slate gray with an indigo-violet brand accent, for the default workspace that needs a brand feel |

The deepest surface in dark mode is `#161616`, `#1B1815` or `#0E1320`, never pure black `#000000`; surfaces brighten in the order `canvas` → `sunken` → `panel` → `node` → `raised` (adjacent levels may share a color in light mode), so hierarchy stays discernible in dark mode. `surface/scrim`, `accent/subtle`, `state/*` and `effect/*` carry alpha; the rest are opaque colors.

#### Semantic colors

##### Graphite

| Figma variable (`Color`) | Rust field | Light | Dark |
|---|---|---|---|
| `surface/canvas` | `colors.surface.canvas` | `#F3F3F3` | `#161616` |
| `surface/panel` | `colors.surface.panel` | `#FFFFFF` | `#1E1E1E` |
| `surface/sunken` | `colors.surface.sunken` | `#F7F7F7` | `#191919` |
| `surface/raised` | `colors.surface.raised` | `#FFFFFF` | `#262626` |
| `surface/node` | `colors.surface.node` | `#FFFFFF` | `#242424` |
| `surface/scrim` | `colors.surface.scrim` | `#00000052` | `#00000080` |
| `text/primary` | `colors.text.primary` | `#1A1A1A` | `#EDEDED` |
| `text/secondary` | `colors.text.secondary` | `#525252` | `#A8A8A8` |
| `text/muted` | `colors.text.muted` | `#6B6B6B` | `#8F8F8F` |
| `text/on_accent` | `colors.text.on_accent` | `#FFFFFF` | `#FFFFFF` |
| `border/default` | `colors.border.default` | `#E0E0E0` | `#333333` |
| `border/subtle` | `colors.border.subtle` | `#EBEBEB` | `#2A2A2A` |
| `border/focus` | `colors.border.focus` | `#2563EB` | `#5B9BFF` |
| `accent/default` | `colors.accent.default` | `#2563EB` | `#2F6FEB` |
| `accent/hover` | `colors.accent.hover` | `#1D4ED8` | `#2563D9` |
| `accent/subtle` | `colors.accent.subtle` | `#2563EB1A` | `#3B82F629` |
| `accent/text` | `colors.accent.text` | `#1D4ED8` | `#7DB1FF` |
| `state/hover` | `colors.state.hover` | `#0000000A` | `#FFFFFF0D` |
| `state/pressed` | `colors.state.pressed` | `#00000014` | `#FFFFFF1A` |
| `state/selected` | `colors.state.selected` | `#2563EB1F` | `#3B82F633` |
| `status/success` | `colors.status.success` | `#15803D` | `#4ADE80` |
| `status/warning` | `colors.status.warning` | `#B45309` | `#FBBF24` |
| `status/danger` | `colors.status.danger` | `#C81E1E` | `#F87171` |
| `status/info` | `colors.status.info` | `#2563EB` | `#60A5FA` |
| `canvas/grid` | `colors.canvas.grid` | `#DADADA` | `#262626` |
| `canvas/edge` | `colors.canvas.edge` | `#8A8A8A` | `#6E6E6E` |
| `canvas/edge_active` | `colors.canvas.edge_active` | `#2563EB` | `#5B9BFF` |
| `canvas/port` | `colors.canvas.port` | `#737373` | `#8F8F8F` |
| `effect/shadow` | `colors.effect.shadow` | `#0000001F` | `#00000099` |
| `effect/highlight` | `colors.effect.highlight` | `#FFFFFFB3` | `#FFFFFF14` |

##### Paper

| Figma variable (`Color`) | Rust field | Light | Dark |
|---|---|---|---|
| `surface/canvas` | `colors.surface.canvas` | `#F3EEE4` | `#1B1815` |
| `surface/panel` | `colors.surface.panel` | `#FBF8F2` | `#23201C` |
| `surface/sunken` | `colors.surface.sunken` | `#F5F0E6` | `#1E1B18` |
| `surface/raised` | `colors.surface.raised` | `#FFFDF8` | `#2C2823` |
| `surface/node` | `colors.surface.node` | `#FFFDF8` | `#2A2622` |
| `surface/scrim` | `colors.surface.scrim` | `#2B231A52` | `#0000008C` |
| `text/primary` | `colors.text.primary` | `#2B2520` | `#EAE3D6` |
| `text/secondary` | `colors.text.secondary` | `#5E554B` | `#B5AB9C` |
| `text/muted` | `colors.text.muted` | `#73685B` | `#998F80` |
| `text/on_accent` | `colors.text.on_accent` | `#FFFFFF` | `#1B1815` |
| `border/default` | `colors.border.default` | `#E3DACB` | `#3A342D` |
| `border/subtle` | `colors.border.subtle` | `#ECE5D8` | `#2F2A25` |
| `border/focus` | `colors.border.focus` | `#B4532A` | `#E39C73` |
| `accent/default` | `colors.accent.default` | `#B4532A` | `#D98B5F` |
| `accent/hover` | `colors.accent.hover` | `#9A4522` | `#E39C73` |
| `accent/subtle` | `colors.accent.subtle` | `#B4532A1A` | `#D98B5F24` |
| `accent/text` | `colors.accent.text` | `#9A4522` | `#E6A27C` |
| `state/hover` | `colors.state.hover` | `#2B23140A` | `#FFF6E60D` |
| `state/pressed` | `colors.state.pressed` | `#2B231414` | `#FFF6E61A` |
| `state/selected` | `colors.state.selected` | `#B4532A1F` | `#D98B5F33` |
| `status/success` | `colors.status.success` | `#367033` | `#8BC48A` |
| `status/warning` | `colors.status.warning` | `#975A06` | `#E0B35A` |
| `status/danger` | `colors.status.danger` | `#B42318` | `#EF8A7A` |
| `status/info` | `colors.status.info` | `#2F6B9A` | `#8DB8DB` |
| `canvas/grid` | `colors.canvas.grid` | `#E2D9C9` | `#2A2622` |
| `canvas/edge` | `colors.canvas.edge` | `#8F8170` | `#75695C` |
| `canvas/edge_active` | `colors.canvas.edge_active` | `#B4532A` | `#E39C73` |
| `canvas/port` | `colors.canvas.port` | `#73685B` | `#998F80` |
| `effect/shadow` | `colors.effect.shadow` | `#3A2A1424` | `#00000099` |
| `effect/highlight` | `colors.effect.highlight` | `#FFFFFFCC` | `#FFF6E61A` |

##### Tide

| Figma variable (`Color`) | Rust field | Light | Dark |
|---|---|---|---|
| `surface/canvas` | `colors.surface.canvas` | `#EEF2F7` | `#0E1320` |
| `surface/panel` | `colors.surface.panel` | `#F8FAFC` | `#141A29` |
| `surface/sunken` | `colors.surface.sunken` | `#F1F5F9` | `#111725` |
| `surface/raised` | `colors.surface.raised` | `#FFFFFF` | `#1B2234` |
| `surface/node` | `colors.surface.node` | `#FFFFFF` | `#192032` |
| `surface/scrim` | `colors.surface.scrim` | `#0F172A52` | `#0000008C` |
| `text/primary` | `colors.text.primary` | `#0F172A` | `#E6EAF2` |
| `text/secondary` | `colors.text.secondary` | `#475569` | `#A3AEC2` |
| `text/muted` | `colors.text.muted` | `#5F6E82` | `#8592AB` |
| `text/on_accent` | `colors.text.on_accent` | `#FFFFFF` | `#FFFFFF` |
| `border/default` | `colors.border.default` | `#DCE3EC` | `#273047` |
| `border/subtle` | `colors.border.subtle` | `#E7ECF2` | `#1F2739` |
| `border/focus` | `colors.border.focus` | `#5B4FE0` | `#A6A0FF` |
| `accent/default` | `colors.accent.default` | `#5B4FE0` | `#5F55EA` |
| `accent/hover` | `colors.accent.hover` | `#4A3FCC` | `#5248DB` |
| `accent/subtle` | `colors.accent.subtle` | `#5B4FE01A` | `#7C74FF29` |
| `accent/text` | `colors.accent.text` | `#4A3FCC` | `#A6A0FF` |
| `state/hover` | `colors.state.hover` | `#0F172A0A` | `#C8D2FF0D` |
| `state/pressed` | `colors.state.pressed` | `#0F172A14` | `#C8D2FF1A` |
| `state/selected` | `colors.state.selected` | `#5B4FE01F` | `#7C74FF33` |
| `status/success` | `colors.status.success` | `#0F7B55` | `#34D399` |
| `status/warning` | `colors.status.warning` | `#A84E07` | `#FBBF24` |
| `status/danger` | `colors.status.danger` | `#D02A1E` | `#F87171` |
| `status/info` | `colors.status.info` | `#0B66C2` | `#60A5FA` |
| `canvas/grid` | `colors.canvas.grid` | `#D5DDE8` | `#1A2133` |
| `canvas/edge` | `colors.canvas.edge` | `#7D8DA3` | `#56627E` |
| `canvas/edge_active` | `colors.canvas.edge_active` | `#5B4FE0` | `#A6A0FF` |
| `canvas/port` | `colors.canvas.port` | `#5F6E82` | `#8592AB` |
| `effect/shadow` | `colors.effect.shadow` | `#0F172A1F` | `#00000099` |
| `effect/highlight` | `colors.effect.highlight` | `#FFFFFFB3` | `#C8D2FF14` |

#### Contrast

All palettes must satisfy the contrast checks in [Acceptance and tests](#acceptance-and-tests). Key ratios of the built-in palettes:

| Palette | Mode | `text/primary` on `surface/panel` | `text/muted` minimum | `text/on_accent` on `accent/default` | `canvas/edge` on `surface/canvas` |
|---|---|---|---|---|---|
| Graphite | Light | 17.40 | 4.80 | 5.17 | 3.11 |
| Graphite | Dark | 14.24 | 4.68 | 4.57 | 3.55 |
| Paper | Light | 14.27 | 4.70 | 4.99 | 3.28 |
| Paper | Dark | 12.71 | 4.60 | 6.57 | 3.31 |
| Tide | Light | 17.06 | 4.62 | 5.77 | 3.01 |
| Tide | Dark | 14.40 | 5.05 | 5.28 | 3.04 |

### Accent override

When `ThemePreference::accent_override` is `Some(color)`, `AppTheme::resolve` replaces `accent/default` with it and derives the other accent colors:

| Token | Derivation rule |
|---|---|
| `accent/default` | The override color with alpha set to 1. |
| `accent/hover` | Mixed with black at 80:20 in Light and with white at 80:20 in Dark. |
| `accent/subtle` | The override color with alpha 0.10 (Light) or 0.16 (Dark). |
| `accent/text` | Reaches 4.5 against all five surfaces `surface/panel`, `surface/canvas`, `surface/node`, `surface/raised` and `surface/sunken`; when short, adjust along lightness until it does. |
| `text/on_accent` | Among white, black, `surface/canvas` and `surface/panel`, take the one with the highest minimum contrast against `accent/default` and `accent/hover`; on a tie take white. |
| `border/focus` | Reaches 3 against `surface/panel` and `surface/sunken`; when short, adjust along lightness until it does. |
| `canvas/edge_active` | Reaches 3 against `surface/canvas`; when short, adjust along lightness until it does. |
| `state/selected` | The override color, with alpha kept from the palette's original `state/selected`. |

`accent/default` itself is not adjusted, to preserve the brand color the user chose; the derived results must satisfy the entire [Contrast](#contrast) table. The focus ring and selected edges may deviate from the override color itself in exchange for readability.

### External palettes

`ThemeRegistry` holds the built-in palettes and external palettes. An external palette provides `id`, `name`, `light` and `dark` as JSON or TOML; `light` and `dark` are flat tables whose keys are token names, that is, Figma variable names with the first prefix segment removed (for example `"surface/canvas": "#F3F3F3"`). `load_palette` parses it into a `ColorPalette`.

- Unknown fields are ignored, so palette files from a newer version still load in an older version.
- A missing token or an unparsable color returns `PaletteError` naming the mode and the token; defaults are not filled in, to avoid combinations that look usable but are unreadable.
- A palette that fails the contrast checks is **refused** with `PaletteError::Contrast`, listing the failing token pairs. Rationale: once an external palette takes effect it covers the entire interface, and a warning is not enough to prevent a user from getting an unreadable interface; refusing lets the author see the reason at load time.
- An `id` that collides with a built-in palette is refused; between external palettes with the same name, the later load replaces the earlier one.

### Token naming

Figma variable names correspond one to one with Rust fields: after removing the first segment (the style or color mode name), the remaining `/` correspond to struct levels, and each name segment is the field name, all in `snake_case`.

The Figma plan Openflow uses allows only one mode per variable collection, so styles and color modes are expressed with variable group prefixes rather than collection modes:

| Figma | Rust |
|---|---|
| Collection `Color`, variable `<Palette> <Light\|Dark>/<group>/<name>`, e.g. `Graphite Light/surface/canvas` | `colors.surface.canvas` in `light` of palette `graphite` |
| Collection `Style`, variable `<Precision\|Tactile>/<group>/<name>`, e.g. `Tactile/radius/md` | `StyleTokens::for_style(StyleTheme::Tactile).radius.md` |
| Collection `Style`, variable `<Style>/font/size_md` | `style.font.size_md` |
| Shadow style `<Style> · <Palette Mode>/elevation/{panel,popover,node,control}` | `AppTheme::shadow(Elevation::Panel)` and so on; parameters come from `style.elevation.*` and the color from `colors.effect.shadow`; every level adds the top inner highlight, and `popover` additionally adds background blur `style.material.backdrop_blur` |
| Shadow style `<Style> · <Palette Mode>/highlight/top` | `AppTheme::top_highlight()`; the offset comes from `style.highlight.offset_y` and the color from `colors.effect.highlight` |

Shadow blur, offset and spread are bound to `Style` variables, and the color is bound to a `Color` variable. Each preview frame binds only one prefix group; to switch to another combination, replace each binding inside the frame with the variable of the same token name under the target prefix (the note next to the frame `03 · Workspace Preview` gives the script). If the Figma plan supports multiple modes, the prefixes become collection modes and token names stay unchanged.

### Logging and cross-cutting requirements

| Item | Handling |
|---|---|
| Logging | `debug`: theme resolution finished (`style`, `palette`, `mode`); `warn`: an external palette was refused (`palette_id`, error category, number of failing pairs), and a palette id in the preference was not registered and fell back. Never record palette file paths or content |
| i18n | Produces no UI strings. `ui` localizes the `PaletteError` variants and the display names of styles, palettes and appearance modes; the `name` of a built-in palette only serves as the default display name for external palettes |
| Data safety | Does not read or write user data; the preference is saved by `ui` → `app` → `workspace` |
| Cancellation and progress | Not applicable: all operations are synchronous and short |
| Failure and degradation | An external palette failure affects only that palette; when the preference points to a missing palette, fall back to `graphite`; when background blur is unavailable, overlays fall back to opaque surfaces |
| Performance | `AppTheme::resolve` takes no more than 50µs; `AppTheme` is shared via `Arc` and reads do not copy; reading tokens per frame on the canvas does not allocate |
| Platform | On macOS `System` is driven by system appearance notifications; Windows and Linux rely on the window appearance GPUI provides and resolve as `Dark` when unavailable (consistent with the `master` default) |
| Security and privacy | External palettes are untrusted input: file size limited to 64 KiB, colors accept only `#rrggbb` and `#rrggbbaa` |

## Contracts

### What this module provides

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum StyleTheme { #[default] Precision, Tactile }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppearanceMode { System, Light, #[default] Dark }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolvedMode { Light, Dark }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct ThemePreference {
    pub style: StyleTheme,
    pub palette: PaletteId,
    pub appearance: AppearanceMode,
    pub accent_override: Option<Rgba>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PaletteId(pub String);

impl Default for PaletteId {
    fn default() -> Self {
        PaletteId("graphite".into())
    }
}

#[derive(Clone, Debug)]
pub struct ColorPalette {
    pub id: PaletteId,
    pub name: String,
    pub light: ColorTokens,
    pub dark: ColorTokens,
}

#[derive(Clone, Debug)]
pub struct ColorTokens {
    pub surface: SurfaceColors,
    pub text: TextColors,
    pub border: BorderColors,
    pub accent: AccentColors,
    pub state: StateColors,
    pub status: StatusColors,
    pub canvas: CanvasColors,
    pub effect: EffectColors,
}

#[derive(Clone, Debug)]
pub struct SurfaceColors { pub canvas: Hsla, pub panel: Hsla, pub sunken: Hsla, pub raised: Hsla, pub node: Hsla, pub scrim: Hsla }
#[derive(Clone, Debug)]
pub struct TextColors { pub primary: Hsla, pub secondary: Hsla, pub muted: Hsla, pub on_accent: Hsla }
#[derive(Clone, Debug)]
pub struct BorderColors { pub default: Hsla, pub subtle: Hsla, pub focus: Hsla }
#[derive(Clone, Debug)]
pub struct AccentColors { pub default: Hsla, pub hover: Hsla, pub subtle: Hsla, pub text: Hsla }
#[derive(Clone, Debug)]
pub struct StateColors { pub hover: Hsla, pub pressed: Hsla, pub selected: Hsla }
#[derive(Clone, Debug)]
pub struct StatusColors { pub success: Hsla, pub warning: Hsla, pub danger: Hsla, pub info: Hsla }
#[derive(Clone, Debug)]
pub struct CanvasColors { pub grid: Hsla, pub edge: Hsla, pub edge_active: Hsla, pub port: Hsla }
#[derive(Clone, Debug)]
pub struct EffectColors { pub shadow: Hsla, pub highlight: Hsla }

#[derive(Clone, Debug)]
pub struct StyleTokens {
    pub default_size: gpui_kit::component::Size,
    pub radius: RadiusTokens,
    pub border: BorderTokens,
    pub space: SpaceTokens,
    pub font: FontTokens,
    pub elevation: ElevationTokens,
    pub highlight: HighlightTokens,
    pub material: MaterialTokens,
    pub canvas: CanvasStyleTokens,
}

impl StyleTokens {
    pub fn for_style(style: StyleTheme) -> &'static StyleTokens;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Elevation { Control, Node, Panel, Popover }

#[derive(Clone, Debug)]
pub struct AppTheme {
    pub style_theme: StyleTheme,
    pub palette: PaletteId,
    pub mode: ResolvedMode,
    pub style: StyleTokens,
    pub colors: ColorTokens,
}

impl gpui_kit::Global for AppTheme {}

impl AppTheme {
    pub fn resolve(style: StyleTheme, palette: &ColorPalette, mode: ResolvedMode, accent_override: Option<Rgba>) -> AppTheme;
    pub fn font_family(&self, role: TypographyRole) -> &'static str;
    pub fn shadow(&self, elevation: Elevation) -> Vec<BoxShadow>;
    pub fn top_highlight(&self) -> Option<BoxShadow>;
}

pub fn install(theme: AppTheme, cx: &mut gpui_kit::App);
pub fn apply_to_kit(theme: &AppTheme, kit: &mut gpui_kit::component::Theme);

impl AppearanceMode {
    pub fn resolve(self, system: Option<ResolvedMode>) -> ResolvedMode;
}

pub struct ThemeRegistry { palettes: Vec<ColorPalette> }

impl ThemeRegistry {
    pub fn with_builtins() -> ThemeRegistry;
    pub fn load_palette(&mut self, source: &str, format: PaletteFormat) -> Result<PaletteId, PaletteError>;
    pub fn palette(&self, id: &PaletteId) -> Option<&ColorPalette>;
    pub fn palettes(&self) -> impl Iterator<Item = &ColorPalette>;
    pub fn resolve(&self, preference: &ThemePreference, system: Option<ResolvedMode>) -> AppTheme;
}

#[derive(Clone, Copy, Debug)]
pub enum PaletteFormat { Json, Toml }

pub fn install(theme: AppTheme, cx: &mut gpui_kit::App);
pub fn apply_to_kit(theme: &AppTheme, kit: &mut gpui_kit::component::Theme);
```

| Item | Notes |
|---|---|
| `ThemePreference` | Defaults to `Precision`, `graphite`, `Dark` and no override; missing fields take defaults and unknown fields are ignored. `accent_override` serializes as `#rrggbb`; an invalid color when reading falls back to `None` while other fields are read as usual |
| `PaletteId` | Built-ins are `graphite`, `paper` and `tide` |
| `AppearanceMode::resolve` | `System` takes `system`, and `Dark` when `system` is `None` |
| `ThemeRegistry::resolve` | When the palette id is not registered, uses `graphite` and logs `warn`; never fails |
| `AppTheme::resolve` | `style` decides `StyleTokens::for_style` and `style_theme`; `accent_override` is derived per [Accent override](#accent-override) |
| `AppTheme::font_family` | Returns the resolved UI or monospace family for the role from `style.font` |
| `AppTheme::shadow` | Returns the shadow sequence of that level; shadows with zero values (such as Precision's panels) return an empty sequence |
| `AppTheme::top_highlight` | Returns `None` when `highlight.offset_y` is 0 |
| `install` | Resolves the UI and monospace families from `cx.text_system().all_font_names()`, writes them to `theme.style.font.family` and `theme.style.font.mono_family`, calls `cx.set_global(theme.clone())`, then `Theme::change(mode, None, cx)`, then `Theme::update(cx, \|kit\| apply_to_kit(&theme, kit))` in order. `gpui_kit::init(cx)` must already have run before calling it; `ui` and examples only call this function |
| `apply_to_kit` | Color, geometry, and font mapping is in the table below; chart colors and base colors not listed keep the Kit's own values |

The complete mapping of `apply_to_kit` (the left column is the Kit field, the right column is the `AppTheme` source):

| Kit field | Source |
|---|---|
| `mode` | `mode` |
| `background` | `surface.canvas` |
| `popover` / `popover_foreground` | `surface.panel` / `text.primary` |
| `foreground` | `text.primary` |
| `muted` / `muted_foreground` | `surface.sunken` / `text.muted` |
| `border` / `input` / `window_border` | `border.default` |
| `primary` / `primary_hover` / `primary_active` | `accent.default` / `accent.hover` / `accent.hover` |
| `primary_foreground` | `text.on_accent` |
| `danger` / `danger_hover` / `danger_active` / `danger_foreground` | `status.danger` / `status.danger` / `status.danger` / `text.on_accent` |
| `success`, `warning`, `info` and their `_hover`, `_active`, `_foreground` | The corresponding `status.*` and `text.on_accent` |
| `accent` / `accent_foreground` | `accent.subtle` / `text.primary` |
| `secondary` / `secondary_hover` / `secondary_active` / `secondary_foreground` | `surface.raised` / `state.hover` / `state.pressed` / `text.primary` |
| `ring` / `drag_border` | `border.focus` |
| `selection` / `drop_target` / `list_active` / `tab_active` / `table_active` | `state.selected` |
| `caret` | `text.primary` |
| `link` / `link_hover` / `link_active` | `accent.text` / `accent.hover` / `accent.default` |
| `list` / `list_hover` / `list_even` / `list_head` | `surface.panel` / `state.hover` / `surface.sunken` / `surface.raised` |
| `list_active_border` / `table_active_border` | `border.focus` |
| `list_highlight_foreground` | `accent.text` |
| `table` / `table_hover` / `table_even` / `table_head` / `table_foot` | `surface.panel` / `state.hover` / `surface.sunken` / `surface.raised` / `surface.sunken` |
| `table_head_foreground` / `table_foot_foreground` | `text.secondary` |
| `table_row_border` | `border.subtle` |
| `tab` / `tab_bar` / `tab_bar_segmented` / `tab_foreground` / `tab_active_foreground` | `surface.panel` / `surface.sunken` / `surface.raised` / `text.secondary` / `text.primary` |
| `sidebar` / `sidebar_border` / `sidebar_foreground` | `surface.panel` / `border.default` / `text.secondary` |
| `sidebar_accent` / `sidebar_accent_foreground` | `state.selected` / `text.primary` |
| `sidebar_primary` / `sidebar_primary_foreground` | `accent.default` / `text.on_accent` |
| `scrollbar` / `scrollbar_thumb` / `scrollbar_thumb_hover` | `surface.sunken` / `border.default` / `text.muted` |
| `button` / `button_hover` / `button_active` / `button_foreground` | `surface.raised` / `state.hover` / `state.pressed` / `text.primary` |
| `button_primary` / `button_primary_hover` / `button_primary_active` / `button_primary_foreground` | `accent.default` / `accent.hover` / `accent.hover` / `text.on_accent` |
| `button_secondary` / `button_secondary_hover` / `button_secondary_active` / `button_secondary_foreground` | `surface.raised` / `state.hover` / `state.pressed` / `text.primary` |
| `button_danger`, `button_success`, `button_warning`, `button_info` and their `_hover`, `_active`, `_foreground` | The corresponding `status.*` and `text.on_accent` |
| `group_box` / `group_box_foreground` | `surface.panel` / `text.primary` |
| `description_list_label` / `description_list_label_foreground` | `surface.sunken` / `text.secondary` |
| `progress_bar` / `slider_thumb` | `accent.default` |
| `slider_bar` / `switch` / `skeleton` | `border.default` / `surface.sunken` / `surface.sunken` |
| `switch_thumb` | `surface.panel` |
| `title_bar` / `title_bar_border` | `surface.panel` / `border.default` |
| `status_bar` / `status_bar_border` | `surface.sunken` / `border.default` |
| `overlay` | `surface.scrim` |
| `radius` / `radius_lg` | `style.radius.md` / `style.radius.lg` |
| `font_family` / `mono_font_family` | `style.font.family` / `style.font.mono_family` |
| `font_size` | `style.font.size_md` |
| `shadow` / `focus_ring` | `true` |

`Hsla`, `Rgba` and `BoxShadow` are GPUI types re-exported through GPUI Kit. This package is `library/` control infrastructure, and the GPUI types in the contract are exchanged only between `ui` and the `library/` control packages, never entering business crates. GPUI 0.3.15's `Hsla` and `Rgba` ship with serde (writing `#rrggbbaa` and accepting `#rgb`); `ThemePreference::accent_override` still uses this package's hexadecimal adapter to read and write `#rrggbb`, so the preference format stays stable.

### Token structures

`ColorPalette`, `ColorTokens`, `StyleTokens` and their substructures are closed value types: fields are public, they are not marked `#[non_exhaustive]`, and they do not implement `Default`. Control packages and tests need to construct fake values, and struct literals are part of the contract. New fields only grow per the stability rules and must update every construction site in the same change.

### Required ports

None. The system appearance is read by the caller and passed in as `Option<ResolvedMode>`, and external palettes are passed in as strings.

### Events and errors

```rust
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PaletteError {
    #[error("palette source is too large")]
    TooLarge,
    #[error("palette source cannot be parsed")]
    Parse,
    #[error("missing token {mode}:{token}")]
    MissingToken { mode: ResolvedMode, token: &'static str },
    #[error("invalid color {mode}:{token}")]
    InvalidColor { mode: ResolvedMode, token: &'static str },
    #[error("palette id is reserved")]
    ReservedId,
    #[error("palette fails contrast checks")]
    Contrast { failures: Vec<ContrastFailure> },
}

pub struct ContrastFailure { pub mode: ResolvedMode, pub foreground: &'static str, pub background: &'static str, pub ratio: f32, pub minimum: f32 }
```

`token`, `foreground` and `background` take token names (such as `text/muted`). `ui` maps each variant to a localized message. No events.

### Data formats

- **`ThemePreference`**: written to settings by `ui`, see [Requirements for other modules](#requirements-for-other-modules). Fields only grow; removed or renamed fields must still accept the old name.
- **External palettes**: JSON or TOML with fields `id`, `name`, `light` and `dark`; `light` and `dark` are flat tables mapping token names to colors, and colors are `#rrggbb` or `#rrggbbaa`. Rules are in [External palettes](#external-palettes).

### Concurrency and threading

All functions are synchronous and non-blocking. `AppTheme`, `ColorPalette` and `ThemeRegistry` are `Send + Sync`; `apply_to_kit` and setting global state are called on the UI thread.

### Stability

Tokens only grow; when a new token is mandatory for external palettes, a default derived from existing tokens must also be provided so old palette files keep loading. `StyleTheme` and `Elevation` are `#[non_exhaustive]`.

## Requirements for other modules

- **`ui`**:
  - At startup, before the first frame, use `ThemeRegistry::resolve` to produce `AppTheme`, call `theme::install` to mount it and project it onto the Kit; when the preference or the system appearance changes, resolve everything again and call `install` again.
  - Read the legacy keys `ui.theme` → `appearance` (invalid values treated as `Dark`), `ui.primaryColor` → `accent_override` (a value equal to the legacy default `#409eff` counts as no override); new keys use `ui.theme_style` and `ui.theme_palette`, preserving unknown keys per the [ui data formats](ui.md#data-formats) rules. `ui.radius` is no longer read but its original value is preserved.
  - When the edge coloring setting `canvasEdgeColorMode` is `"theme"`, use `canvas/edge` and `canvas/edge_active`.
  - Do not hard-code colors, corner radii or shadows, see [ui acceptance](ui.md#acceptance-and-tests).
- **`node-graph`**: grid spacing, dot size, edge widths and edge strengths come from `style.canvas.grid_size`, `style.canvas.grid_dot`, `style.canvas.edge_width`, `style.canvas.edge_active_width`, `style.canvas.edge_quiet_width`, `style.canvas.edge_quiet_strength` and `style.canvas.edge_dimmed_strength`, and colors from `colors.canvas.*`; node appearance uses `surface.node`, `border.*`, `style.space.node_padding` and `AppTheme::shadow(Elevation::Node)`. Read the global theme per frame and cache no copies.
- **`rich-text`**: body text, links, selection and code blocks use `text.*`, `accent.text`, `state.selected` and `surface.sunken` respectively.
- **Design file**: the `Style` and `Color` collections and shadow styles in the Figma file are maintained per [Token naming](#token-naming); when adding a token, the design file and the code are updated in the same change.

## Acceptance and tests

- **Token completeness**: the 6 palette modes have the same number of tokens, equal to the number of `ColorTokens` fields; `StyleTokens::for_style` has all fields for both styles.
- **Contrast**: the built-in palettes and every external palette satisfy the table below in both modes; translucent foregrounds are first composited with the background and then computed.

  | Foreground | Background | Minimum ratio |
  |---|---|---|
  | `text/primary`, `text/secondary`, `text/muted`, `accent/text`, `status/*` | `surface/panel`, `surface/canvas`, `surface/node`, `surface/raised`, `surface/sunken` | 4.5 |
  | `text/on_accent` | `accent/default`, `accent/hover` | 4.5 |
  | `canvas/edge`, `canvas/edge_active` | `surface/canvas` | 3 |
  | `canvas/port` | `surface/node` | 3 |
  | `border/focus` | `surface/panel`, `surface.sunken` | 3 |

- **No pure black in dark mode**: in Dark mode no opaque `surface/*` is `#000000`.
- **Accent override**: with arbitrary override colors such as `#409eff`, `#ffff00` and `#000080`, the derived results satisfy the table above.
- **Preference compatibility**: `ThemePreference` can deserialize an empty object, an object with missing fields and an object with unknown fields; an unknown palette id falls back to `graphite`.
- **External palettes**: a missing token, an invalid color, an oversized file, a reserved id and failing contrast each return the corresponding `PaletteError`; unknown fields are ignored.
- **Kit bridge**: after `apply_to_kit`, the mapped fields of the Kit theme match `AppTheme` (GPUI `TestAppContext`).
- **Design file alignment**: export the Figma `Style` and `Color` variables and shadow style names, group them by prefix and remove the prefix, then compare each group as a set with the Rust field paths, with no differences. The export needs a Figma connection, so CI compares against a variable list exported into the repository instead.
- **Legacy settings** (`ui` acceptance): in `master`'s `settings.json` samples, the three values of `ui.theme` and `ui.primaryColor` map correctly, and legacy keys such as `ui.radius` are preserved as-is after saving.

## Open questions

- **Location and discovery of external palettes** (owner question): which subdirectory of the application data directory holds external palette files, and whether the settings interface offers import. Depends on the settings layout of `ui` and `workspace`. The recommendation is `themes/` under the application data directory, listed by `ui` through `app`.
- **Font size and `fontScale`**: whether `font/size_*` should additionally be multiplied by the scale on top of `fontScale`, or expressed in rem. The recommendation is to give tokens as pixels against a rem base, with `ui` scaling the rem base uniformly.
- **Rule values without tokens**: focus ring width and offset, disabled opacity, pressed displacement and overlay opacity have no `StyleTokens` fields, and `ui` needs them. Whether to add them as new tokens is undecided; tokens only grow.
- **Design file alignment input**: the repository does not yet have an exported Figma variable list or an agreed format, so the design file alignment test is not implemented yet.
- **`System` without a system appearance**: GPUI 0.3.15's window appearance always has a value, so when `ui` passes `None` is decided by the `ui` task sheet.
