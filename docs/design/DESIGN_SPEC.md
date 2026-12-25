# Openflow Desktop Design Spec

The design sources are [Openflow · Theme](https://www.figma.com/design/DoruiFxLIlXrBfCn0tEFkG/Openflow?node-id=12-665) and [Openflow · Components](https://www.figma.com/design/DoruiFxLIlXrBfCn0tEFkG/Openflow?node-id=13-4116). Screen examples use Graphite and Precision as the baseline, and the components page additionally shows Tactile. The implementation keeps the three independent dimensions `StyleTheme × ColorPalette × Appearance`; follow-system mode and custom palettes continue to be resolved by `ThemeRegistry`. Sizes are GPUI logical px; Figma size comparison uses 16 px/rem as the baseline.

This document owns token values and control measurements. Principles, derived colors, and motion tokens are in [Design Language](DESIGN_LANGUAGE.md); component selection and interaction states in [Interaction Guidelines](UX_GUIDELINES.md); shared component interfaces in [Component Interfaces](COMPONENTS.md); per-screen goals in [Screen Goals](SCREENS.md); the full design documentation and scenario-based lookup in [the design documentation index](README.md).

Figma board exports (`figma/*.png`) referenced below are local reference exports not committed to Git.

Tokens and palette (`figma/themeTokens.png`) · Core components and states (`figma/themeCore.png`) · Workspace composition preview (`figma/themeWorkspace.png`) · [Work plan](../migration/design-work-plan.md)

## Color Tokens and Rust Mapping

The full Figma variable names are `<palette and mode>/<path in the table below>`, for example `Graphite Dark/accent/default`. Color values are sRGB; eight digits mean `#RRGGBBAA`. The following 30 variables match `library/theme/src/palette.rs` item by item across the six palettes, and **the number of existing built-in color values that need to change is zero**.

| Figma path | `AppTheme` field | Graphite Light | Graphite Dark | Paper Light | Paper Dark | Tide Light | Tide Dark | Usage |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `surface/canvas` | `colors.surface.canvas` | `#F3F3F3` | `#161616` | `#F3EEE4` | `#1B1815` | `#EEF2F7` | `#0E1320` | Window background, main content blank, canvas background |
| `surface/panel` | `colors.surface.panel` | `#FFFFFF` | `#1E1E1E` | `#FBF8F2` | `#23201C` | `#F8FAFC` | `#141A29` | Sidebar, top bar and status bar, editor side panels, ordinary cards |
| `surface/sunken` | `colors.surface.sunken` | `#F7F7F7` | `#191919` | `#F5F0E6` | `#1E1B18` | `#F1F5F9` | `#111725` | Inputs, sunken areas, secondary content |
| `surface/raised` | `colors.surface.raised` | `#FFFFFF` | `#262626` | `#FFFDF8` | `#2C2823` | `#FFFFFF` | `#1B2234` | Overlays, menus, dialogs, outlined button base |
| `surface/node` | `colors.surface.node` | `#FFFFFF` | `#242424` | `#FFFDF8` | `#2A2622` | `#FFFFFF` | `#192032` | Canvas node cards |
| `surface/scrim` | `colors.surface.scrim` | `#00000052` | `#00000080` | `#2B231A52` | `#0000008C` | `#0F172A52` | `#0000008C` | Modal scrim |
| `text/primary` | `colors.text.primary` | `#1A1A1A` | `#EDEDED` | `#2B2520` | `#EAE3D6` | `#0F172A` | `#E6EAF2` | Primary text |
| `text/secondary` | `colors.text.secondary` | `#525252` | `#A8A8A8` | `#5E554B` | `#B5AB9C` | `#475569` | `#A3AEC2` | Secondary text |
| `text/muted` | `colors.text.muted` | `#6B6B6B` | `#8F8F8F` | `#73685B` | `#998F80` | `#5F6E82` | `#8592AB` | Tertiary text, placeholders |
| `text/on_accent` | `colors.text.on_accent` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#1B1815` | `#FFFFFF` | `#FFFFFF` | Primary button text |
| `border/default` | `colors.border.default` | `#E0E0E0` | `#333333` | `#E3DACB` | `#3A342D` | `#DCE3EC` | `#273047` | Outer frames, card and button borders |
| `border/subtle` | `colors.border.subtle` | `#EBEBEB` | `#2A2A2A` | `#ECE5D8` | `#2F2A25` | `#E7ECF2` | `#1F2739` | Dividers, table row lines |
| `border/focus` | `colors.border.focus` | `#2563EB` | `#5B9BFF` | `#B4532A` | `#E39C73` | `#5B4FE0` | `#A6A0FF` | Focus strokes |
| `accent/default` | `colors.accent.default` | `#2563EB` | `#2F6FEB` | `#B4532A` | `#D98B5F` | `#5B4FE0` | `#5F55EA` | Primary actions, active indicators |
| `accent/hover` | `colors.accent.hover` | `#1D4ED8` | `#2563D9` | `#9A4522` | `#E39C73` | `#4A3FCC` | `#5248DB` | Primary action hover |
| `accent/subtle` | `colors.accent.subtle` | `#2563EB1A` | `#3B82F629` | `#B4532A1A` | `#D98B5F24` | `#5B4FE01A` | `#7C74FF29` | Light emphasis, user message background |
| `accent/text` | `colors.accent.text` | `#1D4ED8` | `#7DB1FF` | `#9A4522` | `#E6A27C` | `#4A3FCC` | `#A6A0FF` | Links, selected item text |
| `state/hover` | `colors.state.hover` | `#0000000A` | `#FFFFFF0D` | `#2B23140A` | `#FFF6E60D` | `#0F172A0A` | `#C8D2FF0D` | Hover overlay |
| `state/pressed` | `colors.state.pressed` | `#00000014` | `#FFFFFF1A` | `#2B231414` | `#FFF6E61A` | `#0F172A14` | `#C8D2FF1A` | Pressed overlay |
| `state/selected` | `colors.state.selected` | `#2563EB1F` | `#3B82F633` | `#B4532A1F` | `#D98B5F33` | `#5B4FE01F` | `#7C74FF33` | Selected item background |
| `status/success` | `colors.status.success` | `#15803D` | `#4ADE80` | `#367033` | `#8BC48A` | `#0F7B55` | `#34D399` | Success |
| `status/warning` | `colors.status.warning` | `#B45309` | `#FBBF24` | `#975A06` | `#E0B35A` | `#A84E07` | `#FBBF24` | Warning |
| `status/danger` | `colors.status.danger` | `#C81E1E` | `#F87171` | `#B42318` | `#EF8A7A` | `#D02A1E` | `#F87171` | Danger |
| `status/info` | `colors.status.info` | `#2563EB` | `#60A5FA` | `#2F6B9A` | `#8DB8DB` | `#0B66C2` | `#60A5FA` | Info |
| `canvas/grid` | `colors.canvas.grid` | `#DADADA` | `#262626` | `#E2D9C9` | `#2A2622` | `#D5DDE8` | `#1A2133` | Canvas grid |
| `canvas/edge` | `colors.canvas.edge` | `#8A8A8A` | `#6E6E6E` | `#8F8170` | `#75695C` | `#7D8DA3` | `#56627E` | Ordinary connections |
| `canvas/edge_active` | `colors.canvas.edge_active` | `#2563EB` | `#5B9BFF` | `#B4532A` | `#E39C73` | `#5B4FE0` | `#A6A0FF` | Active connections |
| `canvas/port` | `colors.canvas.port` | `#737373` | `#8F8F8F` | `#73685B` | `#998F80` | `#5F6E82` | `#8592AB` | Ports |
| `effect/shadow` | `colors.effect.shadow` | `#0000001F` | `#00000099` | `#3A2A1424` | `#00000099` | `#0F172A1F` | `#00000099` | Shadows |
| `effect/highlight` | `colors.effect.highlight` | `#FFFFFFB3` | `#FFFFFF14` | `#FFFFFFCC` | `#FFF6E61A` | `#FFFFFFB3` | `#C8D2FF14` | Top inner highlight |

- **Surface placement**: the app window, pages, and canvas use `surface.canvas`. Ordinary sidebars, the AI sidebar, top bar, status bar, and cards all use `surface.panel`. Dialogs, floating toolbars, and menus use `surface.raised`. Inputs use `surface.sunken`, and canvas nodes use `surface.node`. In Light, panel, raised, and node may share a color; hierarchy is expressed through borders, spacing, scrims, and shadows.
- **Composited states**: in Figma, the primary button pressed state stacks `accent.hover` and `state.pressed`, producing `#1B48C7`, `#3B73DD`, `#914221`, `#E6A57F`, `#453CBF`, `#5E56DF` in table order. Hover and pressed on default outlined buttons also stack the corresponding state colors on `surface.raised`. Composite the upper RGBA layer onto the base color.
- **Disabled**: buttons use Kit's disabled style (solid variants drop the background to 15%, text and icons `muted_foreground` 50%, `gpui-component-0.12.0/src/button/button.rs:1396-1420`), with no additional overall opacity; inputs use a `state_layer(surface.sunken, Hover)` background, `text.muted` text, and no stroke; other custom-drawn controls use 45% overall opacity (`disabled_opacity()`). There is no separate `text/disabled` color variable. Disabled ranks before selected, pressed, and hover.
- **Focus**: `border.focus` uses the 2 px stroke described below and keeps the original size and visible keyboard focus. Where the artwork's primary button focus stroke has the same color as the fill, represent it as a visible ring contrasting with the adjacent surface, using the outer-ring position needed by the contrast check.
- **Semantic colors**: the text of a solid danger button is `surface.canvas`, and the text of a primary button is `text.on_accent`. Status text, borders, and icons take `status.*`, and the state meaning is also expressed through an icon or text.
- **Additional read APIs**: the pressed primary color maps to **NEW: `AppTheme::accent_pressed()`**, the 45% disabled opacity to **NEW: `StyleTokens::disabled_opacity()`**, and the 2 px focus width to **NEW: `StyleTokens::focus_ring_width()`**. These come from component painting and still allow custom palettes to be imported in the existing 30-item format.
- **Derived input border**: `AppTheme::border_control()` keeps all 30 palette values unchanged. It mixes the resolved `border.default` with `text.muted` in sRGB (Light 25% / 75%, Dark 23.4% / 76.6%) and applies `raise_contrast(..., [surface.sunken, surface.panel, surface.raised], 3.0, mode)`. Built-in results are Graphite Light `#888888`, Graphite Dark `#787878`, Paper Light `#8F8577`, Paper Dark `#81786B`, Tide Light `#7E8B9D`, and Tide Dark `#6E7A92`. It is the resting stroke for Input, Textarea, Select, NumberField, and SelectTrigger, and the neutral off-state track fill and stroke for SwitchField, in both styles.

## Geometry, Spacing, and Shadow Mapping

Figma full variable names are `Precision/<path>` or `Tactile/<path>`. Both appearance modes share geometry values. The table below maps item by item to `style.rs`; both styles default to `Size::Medium`. Spacing usage from small to large is given by the table below and the corresponding components; the artwork defines no separate generic spacing set.

| Figma path | `AppTheme` field | Precision | Tactile |
| --- | --- | ---: | ---: |
| `radius/xs` | `style.radius.xs` | 2 | 6 |
| `radius/sm` | `style.radius.sm` | 4 | 8 |
| `radius/md` | `style.radius.md` | 6 | 10 |
| `radius/lg` | `style.radius.lg` | 6 | 14 |
| `radius/full` | `style.radius.full` | 999 | 999 |
| `border/width` | `style.border.width` | 1 | 1 |
| `border/divider_width` | `style.border.divider_width` | 1 | 0 |
| `border/control_width` | `style.border.control_width` | 1 | 0 |
| `space/panel_gap` | `style.space.panel_gap` | 0 | 8 |
| `space/panel_inset` | `style.space.panel_inset` | 0 | 8 |
| `space/panel_padding` | `style.space.panel_padding` | 16 | 16 |
| `space/section_gap` | `style.space.section_gap` | 16 | 16 |
| `space/control_height` | `style.space.control_height` | 32 | 32 |
| `space/control_padding_x` | `style.space.control_padding_x` | 10 | 10 |
| `space/control_gap` | `style.space.control_gap` | 8 | 8 |
| `space/node_padding` | `style.space.node_padding` | 12 | 14 |
| `space/row_height` | `style.space.row_height` | 32 | 32 |
| `space/field_label_gap` | `style.space.field_label_gap` | 6 | 6 |
| `space/field_detail_gap` | `style.space.field_detail_gap` | 4 | 4 |
| `space/field_gap` | `style.space.field_gap` | 12 | 12 |
| `space/row_padding_y` | `style.space.row_padding_y` | 10 | 10 |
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
| `radius/panel` | `style.radius.panel` | 0 | 14 |
| `border/panel_outline` | `style.border.panel_outline` | 0 | 1 |

Shadows are read through `AppTheme::shadow(Elevation::{Control, Node, Panel, Popover})`; all horizontal offsets are 0, node/control spread is 0, and the color is `effect.shadow`. Top inner highlight color is `effect.highlight`; Tactile's vertical offset is 1 px with zero blur and spread. Precision omits zero-strength effects. Tactile overlay backdrop blur is 24 px (Precision 0); if the current window rendering path lacks backdrop blur, implement solid fill, border, and shadow, and record the blur difference in the acceptance result. Canvas sample line widths: Precision ordinary 1.5, active 2, dot diameter 2, already available as `style.canvas.edge_width`, `edge_active_width`, `grid_dot`. Tactile corresponds to the existing 2 / 2.5 / 2. Prompt and sequence lines use `edge_quiet_width` (Precision 1, Tactile 1.5) and `edge_quiet_strength` (0.75); fully dimmed lines multiply their strength by `edge_dimmed_strength` (0.70). A strength is the share of `canvas/edge` mixed into `surface/canvas`.

### Size Set

The `<step>/<field>` entries in the Figma `Size` collection are as follows. Shared custom-drawn controls read fields with the same names as Figma (`SizeMetrics`) through **NEW: `StyleTokens::size_metrics(size)`**; places that can directly match Kit keep using Kit size steps. Kit calls that explicitly customize `Size::Size(_)` keep their original size handling.

Shared buttons project `SizeMetrics` onto Kit `Button`: `action_button`, `action_button_sized`, `IconButton`, and `MultiStateButton` pass `Size::Size(metrics.icon / 0.75)` so Kit's internal icon size equals `metrics.icon`, and set height, horizontal padding, and text size from `SizeMetrics`. Medium is exact (height 32, label 14, icon 16, padding 10, gap 8). Small keeps the exact height 28, padding 10, and icon 14, while Kit's label stays 14 px and its content gap stays 7 px; Large keeps a 14 px label. Call sites that pass `Size::Size(_)` keep Kit's original handling.

| Figma path | Rust mapping | xs | sm | md | lg |
| --- | --- | ---: | ---: | ---: | ---: |
| `*/button_height` | Kit `Button::with_size`; the default step corresponds to `style.space.control_height` | 20 | 28 | 32 | 32 |
| `*/input_height` | Kit `Input/Select::with_size`; the default step corresponds to `style.space.control_height` | 20 | 28 | 32 | 44 |
| `*/text` | Kit `Size` text size; shared reads use `style.size_metrics(size).text` | 12 | 13 | 14 | 16 |
| `*/button_text` | Same as `Size/*/text`, follows the Kit button text step | 12 | 13 | 14 | 16 |
| `*/button_padding_x` | Kit `Button::with_size`, default step `style.space.control_padding_x` | 4 | 10 | 10 | 12 |
| `*/input_padding_x` | Kit `Input::with_size`, default step `style.space.control_padding_x` | 4 | 10 | 10 | 12 |
| `*/gap` | Default step `style.space.control_gap`; the rest follow the Kit size table | 4 | 6 | 8 | 8 |
| `*/icon` | Kit `Icon::with_size`; exceptions per control follow the artwork | 12 | 14 | 16 | 18 |
| `*/switch_width` | Kit `Switch::with_size`, shared reads see below | 28 | 28 | 36 | 44 |
| `*/switch_height` | Kit `Switch::with_size`, shared reads see below | 16 | 16 | 20 | 24 |
| `*/checkbox` | Kit `Checkbox/Radio::with_size`, shared reads see below | 12 | 14 | 16 | 18 |
| `*/tag_text` | Kit `Tag::with_size`, shared reads see below | 10 | 10 | 12 | 14 |
| `*/tag_padding_x` | Kit `Tag::with_size`, shared reads see below | 6 | 6 | 8 | 10 |
| `*/list_row_height` | Default step `style.space.row_height`; menus/trees follow this row | 20 | 28 | 32 | 40 |
| `*/table_row_height` | Kit `Table::with_size`, shared reads see below | 26 | 32 | 32 | 40 |
| `*/tab_height` | Kit `Tab::with_size`, shared reads see below | 20 | 28 | 32 | 36 |
| `*/tab_underline_height` | Kit `Tab::with_size`, shared reads see below | 26 | 30 | 36 | 44 |

### Typography

Figma has no local text styles; the following roles were measured from visible text layers. The AUTO suffix marks the line-box height observed in the samples, which is the GPUI alignment target. UI text uses the native system font stack: `.SystemUIFont` on macOS, which resolves to SF Pro with automatic PingFang SC CJK fallback, and installed system sans on Windows and Linux (`Segoe UI`, `Microsoft YaHei UI`, `Noto Sans CJK SC`, then the gpui-kit platform default). Console, numbers, paths, status, and shortcuts use a probed monospace family in priority order: `JetBrains Mono`, `SF Mono`, `Maple Mono NF CN`, `Menlo`, `Cascadia Mono`, `Consolas`, `DejaVu Sans Mono`, then the platform default monospace; when none is installed, both families fall back to the gpui-kit system default `.SystemUIFont`. `AppTheme` stores both resolved families and `kit.rs` projects them to `kit.font_family` and `kit.mono_font_family`.

| Figma layer usage | Font | Size / line height | Weight | Rust mapping |
| --- | --- | --- | --- | --- |
| Page title (A2, D4, D5, etc.) | System UI | 26 / 36 AUTO | 600 | NEW: `TypographyRole::PageTitle` |
| Modal title | System UI | 16 / 22 AUTO | 600 | `TypographyRole::ModalTitle` |
| Orchestration component family title | System UI | 22 / 31 AUTO | 600 | Reference annotation |
| Screen dialog title (A4, D9) | System UI | 16 / 20 AUTO | 600 | Kit `DialogTitle`: gpui-kit derives the dialog accessible name only from the plain-text `.title()`, so the title must be passed as plain text, and the size and line height follow Kit |
| Generic dialog / settings group title | System UI | 16 / 22 AUTO | 600 | `style.font.size_lg`; NEW: `TypographyRole::SectionTitle` |
| Workspace title bar / AI title | System UI | 14 / 20 AUTO | 600 | `style.font.size_md`; NEW: `TypographyRole::PanelTitle` |
| Controls xs/sm/md/lg | System UI | 12/17, 13/20, 14/20, 16/22 AUTO | 400, buttons / active tabs 500 | `Size/*/{text,button_text}`; NEW: `TypographyRole::Control`, `Button` |
| Body | System UI | 13 / 21 | 400 | NEW: `TypographyRole::Body` |
| Multiline body input | System UI | 14 / 23 | 400 | `style.font.size_md`; NEW: `TypographyRole::Multiline` |
| Sidebar navigation | System UI | 13 / 20 AUTO | 400–500 | NEW: `TypographyRole::Navigation` |
| Supporting text / small labels | System UI | 12 / 18 AUTO | 400/500 | `style.font.size_sm`; NEW: `TypographyRole::Caption`, `FieldLabel` |
| Group eyebrow | System UI | 11 / 16 AUTO | 400–500 | NEW: `TypographyRole::Eyebrow` |
| Tag xs/sm/md/lg | System UI | 10/14, 10/14, 12/17, 14/20 AUTO | 500 | `Size/*/tag_text`; NEW: `TypographyRole::Tag` |
| Kbd / shortcut / status / code | Monospace | 10/13, 11/16, 12/18, 14/20 AUTO | 400 | NEW: `TypographyRole::Shortcut`, `Metadata`, `Code` |

`TypographyRole` provides font family, size, line height, and weight through **NEW: `StyleTokens::typography(role, size)`**. English annotations and decorative titles on the boards, and Lucide vectors, are identified from their reference images; app text uses the roles above. GPUI UI scaling follows the existing preference.

### Change List for the Kit Projection

| Current projection | Target |
| --- | --- |
| `kit.popover: panel` | `surface.raised` |
| `kit.status_bar: sunken` | `surface.panel`; screen examples use `border.subtle` for the boundary |
| `kit.primary_active`, `kit.button_primary_active: accent.hover` | `AppTheme::accent_pressed()` |
| `kit.button_hover`, `kit.button_active: state.hover/pressed` | Default outlined buttons keep the `raised` base and composite the corresponding overlay |
| `kit.secondary`, `kit.button_secondary: raised` | Secondary variant is `state.hover`; outlined variants use the default button style |
| `kit.secondary_hover`, `kit.button_secondary_hover` | Currently `state.hover`; raise to `state.pressed` per the implementation rule, and stack `state.hover` on press |
| `kit.secondary_active`, `kit.button_secondary_active: state.pressed` | `state.selected` |
| `kit.tab_bar: sunken`, `kit.tab_active: state.selected` | `surface.panel` and `surface.raised` |
| `kit.danger_foreground`, `kit.button_danger_foreground: on_accent` | Solid danger buttons use `surface.canvas` |
| `kit.danger_hover/active`, `kit.button_danger_hover/active: status.danger` | Stack `state.hover` / `state.pressed` on the base color |
| `kit.link_hover: accent.hover`, `kit.link_active: accent.default` | Text keeps `accent.text`; interaction uses underline / overlay |
| `kit.switch: sunken`, `kit.switch_thumb: panel` | Off track `border_control()` fill and stroke, thumb `surface.raised`; on track `accent.default`, thumb `text.on_accent`. Kit's single thumb field serves as the off state; the component layer carries the on state. |
| `kit.table_head: raised` | `surface.sunken` |
| `kit.tab_bar_segmented: raised` | Shell uses `state.hover`; segmented selected item uses `surface.raised` |
| `kit.sidebar_border`, `kit.title_bar_border`, `kit.status_bar_border: border.default` | Dividers `border.subtle`; solid panel borders under Precision/Tactile are decided by the corresponding geometry tokens |
| `kit.sidebar_accent_foreground: text.primary` | Navigation selected text `accent.text` |
| `kit.font_family`, `kit.mono_font_family` | Resolved to the native system UI family and probed monospace family on the current platform, stored on `AppTheme`, following the existing scaling preference |
| Component layer of inputs, menus, dialogs | Shared fields take `surface.sunken` with the derived `border_control()` resting stroke, `border_strong()` hover, an inset focus ring, `status.danger` invalid stroke, and no disabled stroke; menus and dialogs use `surface.raised` with the concrete component size and state. |

`kit.rs` owns the global Kit projection; component shells keep semantics consistent when reading `AppTheme`. Kit's generic boolean `shadow` / `focus_ring` cannot express per-step shadows and line widths, so reused components carry the differences at their style extension points. State overlays, spacing, and fonts are implemented per semantic role.

## Control Specs

State priority is disabled, pressed, hover, default; selected is a persistent state, and keyboard focus is independently visible. Hover and pressed states not drawn in the artwork follow the generic overlay; the selected state is used only for controls with persistent selection semantics. Cursors follow [Design Language · Cursors](DESIGN_LANGUAGE.md#cursors): buttons, menu items, tabs, selectable list rows, and cards use the arrow; only links and link-like text use the pointing hand; editable text uses I-beam, and canvas movement and drag areas keep the corresponding action cursor. Icon buttons keep an accessible name and tooltip.

### Buttons

| Variant | Default | Hover | Pressed | Selected / Open |
| --- | --- | --- | --- | --- |
| Primary | `accent.default` / `text.on_accent`, no border | `accent.hover` | `accent.hover` + `state.pressed` | Single commands have no selected state |
| Default / Outline | `surface.raised` / `text.primary`, stroke `border.default` | Base + `state.hover` | Base + `state.pressed` | Prefer Segmented for same-kind switching |
| Secondary | `state.hover` / `text.primary`, no border | `state.pressed` | `state.pressed` + `state.hover` | `state.selected` / `accent.text` |
| Ghost | Transparent / `text.primary` | `state.hover` | `state.pressed` | `state.selected` / `accent.text` |
| Icon | Follows the chosen variant, side length = button height | Same variant | Same variant | Tool toggles follow Ghost or Segmented |
| Danger | `status.danger` / `surface.canvas` | Base + `state.hover` | Base + `state.pressed` | Single commands have no selected state |
| Link | Transparent / `accent.text` | Keeps a legible accent color and shows an underline | `accent.text` + `state.pressed` applied to the hit area | Navigation selection is handled by the owning navigation component |

Font size, height, horizontal padding, icon, and gap read the Size table. Precision xs radius 4, others 6. Tactile xs 8, others 10. Focus ring uses 2 px `border.focus`; disabled rules are in the color notes above. Primary, Default, and Danger use Control elevation in the artwork and drop that layer when pressed. Icons and text use the same foreground color; adjacent segmented buttons share a border, and the outer edge keeps the radius. Extension interactions for Secondary, Danger, and Link come from the general state rules. Secondary actions that appear as `Default/Outline` in screen instances match the screen they appear on. Sizes and variants (`figma/familyButtons.png`) · Button states (`figma/familyButtonStates.png`) · Component set (`figma/variantsButton.png`) · Additional styles (`figma/variantsButtonStyles.png`)

### Inputs, Selection, and Folders

- **Input**: height 20/28/32/44, horizontal padding 4/10/10/12, radius same as buttons, default `surface.sunken`, resting stroke `AppTheme::border_control()` (derived, ≥3:1) at 1 px in both styles. Placeholder `text.muted`, value `text.primary`. Hover stroke becomes `border.strong()`, focus 2 px `border.focus`, error 1 px `status.danger` plus error text below, disabled removes the stroke and uses the `state_layer(surface.sunken, Hover)` surface and `text.muted`. Read-only fields render static `Role::Label` text (`InputField::read_only` / `read_only_value`) with no frame, border, background, or focus stop; they are skipped by Tab order and show a muted em dash when empty.
- **Textarea**: component example 320×88, vertical padding `space.control_gap` 8, horizontal `input_padding_x` 10, radius 6 / 10, body `Multiline` 14/23, wraps. Container width comes from the form; the shared `TextareaField` frame matches Input. A4's prompt uses `TextareaField` at two input heights.
- **Select / Combobox**: same size as Input, chevron at the tail, flips direction when open and keeps the focus stroke. Shared `SelectField` wraps Kit `Select` in the field frame so it owns the single focus ring, hover, invalid, and disabled states; because `SelectState` exposes no open state, its trailing chevron stays static while the menu is open. Menu triggers use the shared `SelectTrigger` with the same field frame (height `metrics.input_height`, padding `input_padding_x`), a trailing chevron that rotates to 180 degrees while open, and a required accessibility label; disabled triggers do not open. The dropdown aligns to the trigger's available width, `surface.raised`, 1 px `border.default`, Popover elevation, radius 6/10, padding 4, row gap 2. List rows take the step's row height, horizontal padding 8, group headings 11/16 muted, selection uses `state.selected` and a check mark. NumberInput's tail increment/decrement buttons, InputTag's internal tags, and remove buttons use the corresponding shared components, allowing content to shrink and wrap.
- **Folder picker**: top label, description below, and the folder path and Choose on one row of equal height. The path slot fills elastically with a minimum width of 0, may visually ellipsize long paths, and the full value stays readable. Choose keeps its own width and moves to the next row when the width is too narrow; the action is disabled while submitting. Uses the existing system folder picker.

Input controls (`figma/familyInput.png`) · Input states and multiline input (`figma/familyInputStates.png`) · Input component set (`figma/variantsInput.png`) · Select component set (`figma/variantsSelect.png`)

### Dialog / AlertDialog

- **Generic Dialog**: component example outer width 392; actual width takes one of the three `layout.dialog_sm/md/lg` steps; 1 px `border.default`, `radius.overlay` (10/16), `surface.raised`, and `Elevation::Overlay`; the top edge sits at 15% of viewport height (minimum 48). Uses a `surface.scrim` scrim. Header padding 12/16, 16/22 semibold title on the left, close button on the right. Body 16, field gap 12, label 4 from the input. The footer example is `surface.sunken`, 12 top/bottom and 16 left/right, actions right-aligned 8 apart, cancel first and the primary action last. These measurements are `style.dialog` (`DialogTokens`): header padding `12` vertical / `16` horizontal, body padding `16`, footer padding `12` vertical / `16` horizontal, action gap `8`.
- **AlertDialog**: component example outer width 440, uniform padding 20, block gap 14, title 16/22, body wraps. Destructive confirmations keep an explicit target and a danger button. Screen instances C3 is 456 wide and D9 is 460 wide, both with 20 padding and 14 block gap. Alert spacing reads `style.dialog.alert_padding` 20 and `style.dialog.alert_gap` 14.
- **New project A4**: outer width 440, border 1, form DialogTokens padding (header 12×16, body 16, footer 12×16), 16/20 title. Inner width 406 = 440 − 2×(16+1). The Folder row fills the body: the path input shrinks with the Choose button keeping its natural width 8 apart. Label and description are 12/18, in-region gap 6, and sections are 16 apart. The initial instruction input is full width and 64 high (two Medium input heights); the footer has a 1 px `border.subtle`, with Cancel and Create right-aligned 8 apart. The A8 existing-content hint keeps the same hierarchy and optional actions.
- **Implementation rules**: the preferred width comes from the corresponding board; the actual outer width is limited to `min(preferred width, available viewport width − 48px)`, and extremely narrow viewports reduce the safe margin according to the available area. Content and fields use `w_full().min_w_0()` inside the layer that has already subtracted padding. Input rows use a shrinkable path slot with a button that keeps its natural width. Long hints and labels wrap normally, and when the action area is too small the whole group wraps or stacks. When the dialog is too tall, the body scrolls and the title and actions stay in the viewport. Focus trapping, focus restoration after close, cancel, errors, and submitting states follow Kit.

Component samples (`figma/familyDialogs.png`) · New project Light (`figma/screenA4NewProjectLight.png`) · New project Dark (`figma/screenA4NewProjectDark.png`) · Existing folder (`figma/screenA8ExistingFolderDark.png`) · Document conflict (`figma/screenC3SaveConflictDark.png`)

### Menus and Overlays

- **DropdownMenu / ContextMenu**: example width 220, content expands with long labels and is clamped to the window. Outer padding 4, 1 px `border.default`, `surface.raised`, Popover elevation, `radius.md` 6/10. Row heights 20/28/32/40, left/right padding 8, row radius 4/8. Reserve an icon/check column on the left as needed; body text is left-aligned, text 12/13/14/16. Shortcuts and submenu arrows line up at the tail; shortcuts use the monospace role at xs 10/13, sm 11/16, md 12/18, lg 14/20, color `text.muted`. Groups are separated by 1 px `border.subtle`; the example divider occupies 2 px (including the lines); dangerous items use `status.danger` text. Ordinary hover uses `state.hover`, pressed `state.pressed`, keyboard highlight and current selection may use `state.selected`, and checked states have a mark. Disabled items are dimmed and use the arrow.
- **Positioning, operability**: mouse triggers anchor at the event position and flip or clamp inside the four window edges; toolbars, dropdowns, and submenus anchor to the trigger. Keep arrow navigation, Esc, outside-click dismissal, registered shortcuts, and focus return. The first column of the canvas empty-space menu is Add node / Undo / Redo, with icons and hints from existing actions; the selected node/edge menu follows the same spec. B2 is the search panel after Add node opens, and the context menu appearance comes from this component family.
- **Tooltip**: 4×8 padding, radius 4/8, background `text.primary`, foreground `surface.canvas`, text 12/18. **Popover** example width 300, padding 12/16, region gap 10, radius 6/14. **Popconfirm** example width 260, padding 12, block gap 10, footer buttons follow confirmation semantics. Overlay anchoring and colors match menus; long body text wraps. Tooltip, headings, and dividers use the normal cursor.

Menu samples (`figma/familyMenus.png`) · Menu component set (`figma/variantsMenu.png`) · Tooltip / Popover / Popconfirm (`figma/familyPopovers.png`)

### Choices, Navigation, and Toolbars

- **Checkbox / Radio**: icon square/circle size 12/14/16/18, size gaps 4/4/8/8; checkbox radius 2/6. Off uses `surface.sunken`, `border.default`. On / Mixed uses the accent color, white check or dash in `text.on_accent`; Radio is distinguished by a center dot. `CheckboxField` uses the exact indicator metrics (16 at Medium, 14 at Small), gap `size_metrics.gap`, minimum row hit height 32 Medium / 28 Small, and a square 32/28 hit target when unlabeled; the whole label and indicator row is one clickable, keyboard-focusable area with an outset focus ring. Switch is 28×16, 28×16, 36×20, 44×24, pill track, padding 2; Off is a neutral `border_control()` track with a `surface.raised` thumb; On is `accent.default` with an on-accent thumb. `SwitchField` uses exact track metrics and a 32/28 minimum row height, with the label and description sharing the clickable row, Space toggling, and the focus ring hugging the track (or the row when label-free). Shared CheckboxField and SwitchField replace bare Kit Checkbox/Switch controls. Pointer-interactive controls use Medium (default) or Small in dense shell/panel rows and never XSmall; XSmall is reserved for inline `Kbd`, `Tag`, count/rolling badges, and icons inside tags (machine-checked by `style_hygiene::xsmall_control`).
- **Segmented**: shell radius `radius.md`, background `surface.sunken` plus 1 px `border.hairline()`, padding 2 and item gap 2 (`border.width × 2`), item height 20/28/32/36 (`metrics.tab_height`), item radius `radius.sm`, track height = item height + 2 × (padding + border) = 26/34/38/42. Selected item is `surface.raised` tinted by `state.selected` + `border.control_width` hairline + `Elevation::Control`, body text 500; unselected uses the secondary color; hover and pressed overlays are shared, and selection stays visible after losing focus. Equal-width/full-width indicators use the measured slot minus the item gap exactly.
- **Tabs**: `Tabs` uses the fixed default Medium size. Solid tabs are 32 px high with `radius.md`, 10 px horizontal padding (`space.control_padding_x`) and a 4 px gap, on a `surface.panel` strip with a 1 px `border.subtle` bottom divider; the selected tab is `surface.raised` with a full 1 px `border.default` stroke and `Elevation::Control`, the others have no fill until `state.hover`; the icon-label gap uses `space.control_gap`. Underline uses the 36 px Kit height, a 2 px `accent.default` selected underline, 1 px bottom divider, `text.primary` selected and `text.secondary` otherwise. Labels use `TypographyRole::Button` 14/20 500 and `metrics.icon` 16 rendered explicitly as tab children with `aria_label` (never Kit's rem `Tab::label` for visible text); disabled uses `disabled_opacity()`. `menu(true)` renders a labeled trailing Small Ghost More trigger (default `design.tabs.more`) with tooltip and a `PopupMenu` of checked/disabled items, never an unlabeled caret. Close buttons use `text.muted`, stay visible on the selected tab and appear on hover or focus elsewhere in a slot that is always reserved; an unsaved dot takes that slot until hover. Tab suffixes stay independent of the label.
- **ChoiceCard / ColorSwatch**: ChoiceCard selected border 2 px `accent.default` (padding compensated by the border delta so content does not shift), unselected 1 px `border.hairline()`, selected check at the top right. ColorSwatch hit target `button_height` (32 Medium / 28 Small), 20 px fill, selected ring 2 px `text.primary` with 2 px gap (28 px total visual), outset focus ring around the hit, hover ring `border.default`, disabled `disabled_opacity()`; `preview_only` shows the 20 px fill without interaction styling.
- **Sidebar / Tree**: global navigation width 232, top/bottom padding 12, left/right 10, nav item height 30, left/right 10, gap 4, radius 6. Section captions use `Caption` 12/18 `text.muted`, left-aligned to the nav item text; each titled group after the first adds `space.section_gap` above. File sidebar width 232, padding 10×8; Files/Outline/Assets/Skills/Templates/Library share the left tab strip. Inspector and Assistant omit the underline; tree container padding 4, 1 px stroke, sm row height 28, 8 left start, radius 4, 14 indent per level. Ordinary `text.primary`, selected `state.selected` + `accent.text`, expanded state shows a chevron, focus is kept. Outline example row height 26, radius 5, status dot 6 px.
- **Workspace tool layer**: B1 top bar 44 high (`layout.workspace_top_bar_height`), horizontal padding 14, item gap 12; inline document tabs use the 36 minimum `layout.workspace_tab_strip_height`, horizontal padding 8, item gap 4 metrics inside the bar, keeping the selected tab visible with its full close control while its label elides and overflowing whole tabs into the labeled `All tabs` menu; status bar 24 high (`layout.workspace_status_bar_height`), horizontal padding 10, item gap 16. The top bar and status bar use `surface.panel` with 1 px `border.subtle` layering. Canvas toolbar and ZoomBar use `FloatingToolbar` at 44 high (`layout.floating_toolbar_height`), horizontal padding 4, item gap 2, radius `radius.md`, 1 px border and `surface.raised`; ZoomBar has minimum width 166 (`layout.zoom_bar_min_width`). The floating toolbar uses 44 high and `radius.md` (6/10): 32 px Medium controls plus 4 px padding and a 1 px border cannot fit the 34 px artwork height, and the toolbar keeps Medium controls. RunBar uses the Floating surface with 1 px border and radius 8; Minimap 168x104, radius 6. Tool toggle states use a selected mark; the top-bar Run action uses Primary when available, labels its scope (`Run selected` / `Run all`; an empty canvas keeps `Run` with a no-generation tooltip), and reserves its widest scope label so neighboring actions stay stable. The Tactile workspace composition follows the style's panel inset/gap/elevation.
- **AI sidebar**: B1 width 400, panel background, Header 44 high / horizontal padding 12, message area padding and item gap 12, Composer uses sunken with a 1 px stroke. The bottom model selector and context readout are separated from the body, and body cards follow the message spec. Narrow windows may keep the current collapse and drag-to-resize split behavior.

Selection controls (`figma/familyChoices.png`) · Checkbox (`figma/variantsCheckbox.png`) · Radio (`figma/variantsRadio.png`) · Switch (`figma/variantsSwitch.png`) · Segmented (`figma/variantsSegmented.png`) · Tabs samples (`figma/familyTabs.png`) · Tabs component set (`figma/variantsTabs.png`) · Sidebar and window bar (`figma/familyShell.png`) · Workspace Light (`figma/screenB1WorkspaceLight.png`) · Workspace Dark (`figma/screenB1WorkspaceDark.png`)

### Cards, Tables, and Settings

- **Card / GroupBox**: generic card background `surface.panel`, 1 px border. GroupBox example width 420, padding and region gap 12/16, radius 6/14, title 16/22. Interactive card hover, pressed, and selected follow [Interaction Guidelines · Interaction States](UX_GUIDELINES.md#interaction-states). Project/Card original is 262×186, radius 8, cover area 118 high, metadata horizontal padding 12, title 13/20 medium, metadata 11/16, progress line 3 px. The cover image and its scrims clip to the actual rounded cover frame bounds. Grid column widths adapt to available space. Asset/GridItem is 190×174, padding 8, item gap 6, radius 6, thumbnail area 172×110, radius 4, 12/18 metadata.
- **Tables**: row heights by step 26/32/32/40, header in secondary text on `surface.sunken`, ordinary rows follow the panel, separators use `border.subtle`. Selectable/openable rows show `state.hover`, `state.pressed`, `state.selected`, and keyboard focus. Project/TableRow is 44 high, the MCP table 30 high (status dot 6), log rows 40, model overview/detail use their own components, and the new text and media model list rows are 48. Text columns may shorten, action columns keep room, and numbers and technical identifiers may use monospace.
- **Settings shell**: D-series baseline 1440×900. Left nav 232, 1 px divider, content top 48 / left and right 48 / bottom 40, section gap 20. Page title 26/36, page actions share the title row and align right; actions wrap when too narrow. The page body scrolls vertically; list/detail layouts follow the per-screen samples. Form pages with explicit saving pin `FormActionsBand` to the bottom at `layout.form_actions_height` 56 with `surface.canvas` and a `border.subtle` top hairline.
- **Preference groups**: settings content column max width 720 (`SETTINGS_COLUMN_MAX_WIDTH`, or the available width in narrow windows), left-aligned under the page title; all cards, group boxes, table surfaces, and list/detail areas on the page fill that column (details below the table) and share left and right edges, with the page title's right-side actions aligned to the column's right edge. Card padding / group gap 12/16, group row padding 10×12, left/right gap 12, primary label and description 2 apart on the left, immediate setting on the right (example Select 150, number 80, Switch natural width). When narrower, descriptions wrap and controls may move below the text.
- **Edit forms**: dialogs, long paths, and credentials use top labels (`space.field_label_gap` 6 above the control), 12 between fields, and description and error below the control at 4; the settings pages no longer use a fixed 84 px left label column. Connectors D5 depicts the MCP table and A2A group, D9 depicts the add form. The existing browser path, Web Search, and Web Fetch settings use group cards with top labels, the same width as other cards on the page; single fields such as paths, keys, and provider selection fill the card width, short numeric fields such as max results and timeout split evenly side by side, and the group save sits after the field stack, aligned right, with errors left below their field. These three groups reuse GroupBox and are placement rules for existing functionality.

Form / GroupBox / Accordion (`figma/familyForms.png`) · Tables (`figma/familyTable.png`) · Table component set (`figma/variantsTable.png`) · Settings components (`figma/familySettings.png`) · Connectors (`figma/screenD5ConnectorsDark.png`) · Add MCP (`figma/screenD9AddMcpServerLight.png`) · Appearance (`figma/screenD4AppearanceLight.png`)

### Feedback and Other Components

| Component | Spec and artwork |
| --- | --- |
| Alert / Notification | Alert example width 380, padding 10×12, icon 10 away, radius 6/10. Base panel + hover, border and icon by semantic color. Notification example width 340, padding 12×14, radius 6/14, raised + border.default + Popover elevation, stacked top right, 14/20 text, semantic icon, and an actionable close button. Feedback (`figma/familyFeedback.png`) · Alert (`figma/variantsAlert.png`) |
| Tag / Badge / Kbd | Tag vertical padding 2, horizontal by Size, radius 2/6. Neutral background pressed + secondary text; accent background panel + accent.subtle / accent.text; semantic variants use the light-emphasis background, with border and text in the corresponding state color. Invalid reference chips inside a Tag add the `status.danger` `CircleAlert` icon and danger label text, never color alone. Badge number example minimum 14×14, radius 999, horizontal padding 4, danger background, `surface.canvas` text. Command keycaps follow [Keycap Tokens](#keycap-tokens). Passive status items keep the arrow. Tag family (`figma/familyTags.png`) · Tag (`figma/variantsTag.png`) · Kbd (`figma/variantsKbd.png`) |
| Tree extras / Empty / Pagination | Empty example width 320, padding 24, item gap 8, radius 6/14, 40×40 hover-color icon container, title 14/20 medium, description 12/18 secondary. Page-level empty state height is decided by the parent; composition in [Interaction Guidelines · Empty, Loading, Error, and Success](UX_GUIDELINES.md#empty-loading-error-and-success). Pagination button gap 4, side length from the button size, current item uses Secondary, disabled follows the general rules. Scrollbar track low contrast, thumb by border.default / text.muted on hover, keeping existing scrolling. Tree, pagination, empty state, and scrollbar (`figma/familyTree.png`) · Empty projects (`figma/screenA6EmptyProjectsLight.png`) |
| Slider / Progress / Spinner / Skeleton | Slider 4-high track, radius 2, pressed track, accent-color progress, 14 px thumb with raised base and 2 px accent border. Progress bar height 6, radius 3, normal accent / error danger, label gap 6. Spinner example diameter 16/24, ProgressCircle 40. Skeleton 10 high, radius 2, gap 8, background state.pressed. Progress and loading (`figma/familyProgress.png`) |
| Accordion / Separator | Accordion collapsed title has a chevron, border 1, radius 6/10, expanded content inside a group follows Form padding. Divider uses border.subtle or border.default inside GroupBox, thickness from divider_width or explicitly defined by the screen, no hit target. Form family (`figma/familyForms.png`) |
| ColorPicker / ImageViewer | Color panel example 200 wide, 10 padding/gap, raised with a stroke, swatches and Hex input. Image viewer uses scrim; example toolbar height 32, 4 padding, 2 gap, radius 6, raised, zoom and close have independent hit areas. Color and images (`figma/familyMediaTools.png`) |
| Message / Attachment / Mention / Command | User bubbles use accent.subtle; assistant body uses panel. The message area allows wrapping, attachments have an icon, name, and a removable action. Mention box example width 260, padding 4, item gap 2, raised, selectable rows marked with selected. Mention footer hints use keycaps and labels per [Keycap Tokens](#keycap-tokens); broken references keep an error icon (`CircleAlert`) and an invalid accessible label/tooltip alongside the danger tint. Global command search references A7. Messages and commands (`figma/familyMessages.png`) · A7 (`figma/screenA7GlobalCommandDark.png`) |
| Agent / Canvas | Tool call, approval, and todo cards example width 376, padding 10, radius 8, sunken + border, compact row gaps 6/8/4. Canvas/Node example width 210, radius 6, node surface, ordinary 1 px border.default, selected 2 px border.focus, title 38 high, body padding 10; port outer diameter 9, stroke 1.5. Add node panel B2 width 420, inner result area padding 6, row gap 2, sm row height, bottom sunken guide bar. Custom-drawn components (`figma/familyCanvas.png`) · B2 (`figma/screenB2AddNodeLight.png`) |
| VideoPlayer / Media | Example 420×273, sunken shell, 1 px stroke, radius 6/14, canvas video area on top, panel control bar below; control area padding 8×10, gap 6, progress track 4 high, icon buttons, time, and speed marker stay in one group, narrow windows adapt with existing capabilities. Media (`figma/familyVideo.png`) |
| Icons | Lucide source component is 24×24; display size by control step and the corresponding artwork; stroke uses the current semantic foreground. Reuse the icon when the existing app icon library provides one with the same name. Lucide icon page (`figma/lucideIcons.png`) |

### Keycap Tokens

Command shortcuts and footer keys use `TypographyRole::Shortcut` at the default size, `text.primary`, `space.control_padding_x` horizontally, `border.width` vertically, `radius.xs`, `border.default` and `surface.raised`. See `crates/ui/src/design/controls.rs` · `shortcut_keycap`.

### Layout Tokens

[Style tokens](../../library/theme/src/style.rs) define these measurements in pixels. See [Page Layout](LAYOUT.md) for placement.

| Inset or gap | px | Surface width | px |
| --- | ---: | --- | ---: |
| `layout.editor_padding_y` | 40 | `layout.popover_width` | 320 |
| `layout.inspector_padding` | 16 | `layout.creative_studio_width` | 460 |
| `layout.field_group_gap` | 20 | `layout.template_preview_width` | 380 |

Shell, form, settings, and canvas layout tokens are identical in Precision and Tactile:

| Token | px |
| --- | ---: |
| `layout.workspace_top_bar_height` | 44 |
| `layout.workspace_top_bar_padding_x` | 14 |
| `layout.workspace_top_bar_gap` | 12 |
| `layout.workspace_tab_strip_height` | 36 |
| `layout.workspace_tab_strip_padding_x` | 8 |
| `layout.workspace_tab_strip_gap` | 4 |
| `layout.workspace_status_bar_height` | 24 |
| `layout.workspace_status_bar_padding_x` | 10 |
| `layout.workspace_status_bar_gap` | 16 |
| `layout.panel_header_height` | 44 |
| `layout.panel_header_padding_x` | 12 |
| `layout.panel_header_gap` | 8 |
| `layout.floating_toolbar_height` | 44 |
| `layout.floating_toolbar_padding_x` | 4 |
| `layout.floating_toolbar_gap` | 2 |
| `layout.zoom_bar_min_width` | 166 |
| `layout.form_actions_height` | 56 |
| `layout.settings_slider_width` | 192 |
| `layout.settings_value_width` | 64 |
| `layout.accent_input_width` | 120 |
| `layout.instructions_textarea_height` | 160 |
| `layout.memory_textarea_height` | 128 |
| `layout.developer_prompt_height` | 192 |
| `layout.about_description_max_width` | 480 |
| `layout.candidate_card_width` | 240 |
| `layout.candidate_thumbnail_height` | 124 |
| `layout.project_table_row_height` | 44 |

`StyleTokens::dialog` (`DialogTokens`) uses the same values in both styles:

| Token | px |
| --- | ---: |
| `dialog.header_padding_x` | 16 |
| `dialog.header_padding_y` | 12 |
| `dialog.body_padding` | 16 |
| `dialog.footer_padding_x` | 16 |
| `dialog.footer_padding_y` | 12 |
| `dialog.action_gap` | 8 |
| `dialog.alert_padding` | 20 |
| `dialog.alert_gap` | 14 |

### Home, Project, and Asset Layouts

- **A1 Home**: a populated Home paints the page with `AppTheme::home_background()`. Main area top 56 / left and right 48 / bottom 40, section gap 28. The greeting uses `Display` with no wash; the command palette button shares its row and centers on the title line. Composer is a panel with a single 1 px border, radius 10, padding 16, item gap 12, and the existing focus shadow; a file drag recolors the same border and fill through a frameless `DropZone`. Quick start is four equal cards when the measured main column is at least `layout.reading_width` 720, otherwise two, and always two under Compact, with `layout.grid_gutter`; Continue creating follows Quick start in the main column. Activity column width 300, padding 16, item gap 14, separated from the main area by panel and a vertical divider; the Assistant activity panel is bordered, padded, and hugs its content.
- **A2/A3 Projects** uses one filter bar below the title and count. Equal columns wrap at a 240 px minimum.
- **A5 Welcome** fills the window without a sidebar or divider. Pair the first step with a rounded 4:3 art card. Use Primary, Outline and Ghost for creating, opening and resuming a project respectively.
- **C4 Asset library**: follows the projects page title and outer margins, library area column gap 16. Thumbnail cards and details use the corresponding panel colors; selection, import, and preview follow existing actions. C5–C6 use media preview; C7/C9 are adding to the canvas and its feedback.

## Reference Image Index

PNGs are exported directly from Figma nodes. They provide visual reference at reduced scale; sizes follow the Figma nodes and the measurements in this document. The `04 · Component Library (backup)` page under Components is a historical backup; use the main version on the same page as the implementation basis.

### Screen Components

| Component | Figma node | PNG |
| --- | --- | --- |
| Project/Card | `39:15172` | `figma/projectCard.png` |
| Project/TableRow | `39:15432` | `figma/projectTableRow.png` |
| Asset/GridItem | `39:17278` | `figma/assetGridItem.png` |
| Settings/ProviderRow | `39:17903` | `figma/settingsProviderRow.png` |
| Settings/ModelRow | `39:17955` | `figma/settingsModelRow.png` |
| Settings/LogRow | `39:19225` | `figma/settingsLogRow.png` |
| Agent/ToolCall | `39:24577` | `figma/agentToolCall.png` |
| Agent/PatchApproval | `39:24587` | `figma/agentPatchApproval.png` |
| Agent/Todo | `39:24602` | `figma/agentTodo.png` |
| Settings/MCP servers table | `39:28442` | `figma/settingsMcpServers.png` |
| Settings/Text model row | `45:37544` | `figma/settingsTextModelRow.png` |
| Settings/Media model row | `45:37729` | `figma/settingsMediaModelRow.png` |

### Theme / 05 · Screens

A is home and projects, B is workspace, C is documents and assets, D is settings. The plugin marketplace and some existing settings subpages have no dedicated screen boards; they reuse the corresponding shell and components. B2 depicts the add-node search, and the canvas context menu uses the Menu component set (`figma/variantsMenu.png`). The folder field takes A4; standalone generic Tooltip, Tag, Empty, and other boards appear above.

| Screen | Graphite Light | Graphite Dark |
| --- | --- | --- |
| A1 · Home | Light (`figma/screenA1HomeLight.png`) (`39:20028`) | Dark (`figma/screenA1HomeDark.png`) (`34:14089`) |
| A2 · Projects · Grid | Light (`figma/screenA2ProjectGridLight.png`) (`39:20882`) | Dark (`figma/screenA2ProjectGridDark.png`) (`39:14983`) |
| A3 · Projects · List | Light (`figma/screenA3ProjectListLight.png`) (`39:21028`) | Dark (`figma/screenA3ProjectListDark.png`) (`39:15230`) |
| A4 · New project | Light (`figma/screenA4NewProjectLight.png`) (`39:21204`) | Dark (`figma/screenA4NewProjectDark.png`) (`39:15515`) |
| A5 · Welcome | Light (`figma/screenA5WelcomeLight.png`) (`39:21372`) | Dark (`figma/screenA5WelcomeDark.png`) (`39:15658`) |
| A6 · Projects · Empty state | Light (`figma/screenA6EmptyProjectsLight.png`) (`39:21437`) | Dark (`figma/screenA6EmptyProjectsDark.png`) (`39:15837`) |
| A7 · Global command palette | Light (`figma/screenA7GlobalCommandLight.png`) (`39:21527`) | Dark (`figma/screenA7GlobalCommandDark.png`) (`39:16025`) |
| A8 · Projects · Folder already has content | Light (`figma/screenA8ExistingFolderLight.png`) (`41:29140`) | Dark (`figma/screenA8ExistingFolderDark.png`) (`40:28599`) |
| B1 · Workspace · Canvas + AI assistant | Light (`figma/screenB1WorkspaceLight.png`) (`39:20219`) | Dark (`figma/screenB1WorkspaceDark.png`) (`34:14284`) |
| B2 · Workspace · Add node | Light (`figma/screenB2AddNodeLight.png`) (`39:21744`) | Dark (`figma/screenB2AddNodeDark.png`) (`37:14669`) |
| B3 · Workspace · Run result awaiting review | Light (`figma/screenB3ReviewRunLight.png`) (`41:30359`) | Dark (`figma/screenB3ReviewRunDark.png`) (`41:29511`) |
| C1 · Document · Rich text | Light (`figma/screenC1RichTextLight.png`) (`39:22058`) | Dark (`figma/screenC1RichTextDark.png`) (`39:16243`) |
| C2 · Document and canvas split | Light (`figma/screenC2DocumentSplitLight.png`) (`39:22193`) | Dark (`figma/screenC2DocumentSplitDark.png`) (`39:16476`) |
| C3 · Document · Save conflict | Light (`figma/screenC3SaveConflictLight.png`) (`39:22445`) | Dark (`figma/screenC3SaveConflictDark.png`) (`39:16801`) |
| C4 · Asset library | Light (`figma/screenC4AssetLibraryLight.png`) (`39:22712`) | Dark (`figma/screenC4AssetLibraryDark.png`) (`39:17051`) |
| C5 · Asset preview · Image | Light (`figma/screenC5ImagePreviewLight.png`) (`39:22876`) | Dark (`figma/screenC5ImagePreviewDark.png`) (`39:17346`) |
| C6 · Asset preview · Video | Light (`figma/screenC6VideoPreviewLight.png`) (`39:23062`) | Dark (`figma/screenC6VideoPreviewDark.png`) (`39:17532`) |
| C7 · Asset dragged into canvas | Light (`figma/screenC7DragAssetLight.png`) (`39:23245`) | Dark (`figma/screenC7DragAssetDark.png`) (`39:19456`) |
| C8 · Document · Confirm overwriting the disk version | Light (`figma/screenC8OverwriteDocumentLight.png`) (`41:29913`) | Dark (`figma/screenC8OverwriteDocumentDark.png`) (`41:28714`) |
| C9 · Asset · Added to canvas | Light (`figma/screenC9AssetAddedLight.png`) (`41:31402`) | Dark (`figma/screenC9AssetAddedDark.png`) (`41:30805`) |
| C10 · Document · Saved | Light (`figma/screenC10DocumentSavedLight.png`) (`41:31743`) | Dark (`figma/screenC10DocumentSavedDark.png`) (`41:31146`) |
| C11 · Document split · Disk version loaded | Light (`figma/screenC11DiskVersionLoadedLight.png`) (`41:32315`) | Dark (`figma/screenC11DiskVersionLoadedDark.png`) (`41:31999`) |
| D1 · Settings · Text model overview | Light (`figma/screenD1ModelOverviewLight.png`) (`39:23548`) | Dark (`figma/screenD1ModelOverviewDark.png`) (`39:17715`) |
| D2 · Settings · Edit provider | Light (`figma/screenD2EditProviderLight.png`) (`39:23662`) | Dark (`figma/screenD2EditProviderDark.png`) (`39:17982`) |
| D3 · Settings · Edit model | Light (`figma/screenD3EditModelLight.png`) (`39:23809`) | Dark (`figma/screenD3EditModelDark.png`) (`39:18129`) |
| D4 · Settings · Appearance | Light (`figma/screenD4AppearanceLight.png`) (`39:20508`) | Dark (`figma/screenD4AppearanceDark.png`) (`39:18279`) |
| D5 · Settings · Connectors | Light (`figma/screenD5ConnectorsLight.png`) (`39:23959`) | Dark (`figma/screenD5ConnectorsDark.png`) (`39:18626`) |
| D6 · Settings · Logs and diagnostics | Light (`figma/screenD6DiagnosticsLight.png`) (`39:24055`) | Dark (`figma/screenD6DiagnosticsDark.png`) (`39:19021`) |
| D7 · Settings · Export diagnostics bundle | Light (`figma/screenD7ExportDiagnosticsLight.png`) (`39:24174`) | Dark (`figma/screenD7ExportDiagnosticsDark.png`) (`39:19286`) |
| D8 · Settings · Diagnostics bundle exported | Light (`figma/screenD8DiagnosticsExportedLight.png`) (`39:24316`) | Dark (`figma/screenD8DiagnosticsExportedDark.png`) (`39:19732`) |
| D9 · Settings · Add MCP server | Light (`figma/screenD9AddMcpServerLight.png`) (`39:24446`) | Dark (`figma/screenD9AddMcpServerDark.png`) (`39:19864`) |
| D10 · Settings · Failed to fetch model list | Light (`figma/screenD10ModelFetchFailedLight.png`) (`41:30226`) | Dark (`figma/screenD10ModelFetchFailedDark.png`) (`41:29356`) |
| D11 · Settings · Model list fetched | Light (`figma/screenD11ModelsFetchedLight.png`) (`41:32740`) | Dark (`figma/screenD11ModelsFetchedDark.png`) (`41:32631`) |
| D12 · Settings · Text models | Light (`figma/screenD12TextModelsLight.png`) (`45:37796`) | Dark (`figma/screenD12TextModelsDark.png`) (`45:37417`) |
| D13 · Settings · Media models | Light (`figma/screenD13MediaModelsLight.png`) (`45:37963`) | Dark (`figma/screenD13MediaModelsDark.png`) (`45:37596`) |
| D14 · Settings · Text models · Edit V3 | Light (`figma/screenD14EditDeepSeekV3Light.png`) (`45:41759`) | Dark (`figma/screenD14EditDeepSeekV3Dark.png`) (`45:41283`) |
| D15 · Settings · Text models · DeepSeek Flash | Light (`figma/screenD15DeepSeekFlashLight.png`) (`45:39732`) | Dark (`figma/screenD15DeepSeekFlashDark.png`) (`45:38181`) |
| D16 · Settings · Text models · Saved | Light (`figma/screenD16TextModelSavedLight.png`) (`45:39899`) | Dark (`figma/screenD16TextModelSavedDark.png`) (`45:38348`) |
| D17 · Settings · Media models · Image | Light (`figma/screenD17ImageModelsLight.png`) (`45:40067`) | Dark (`figma/screenD17ImageModelsDark.png`) (`45:38516`) |
| D18 · Settings · Media models · Video | Light (`figma/screenD18VideoModelsLight.png`) (`45:40228`) | Dark (`figma/screenD18VideoModelsDark.png`) (`45:38677`) |
| D19 · Settings · Media models · Audio | Light (`figma/screenD19AudioModelsLight.png`) (`45:40398`) | Dark (`figma/screenD19AudioModelsDark.png`) (`45:38847`) |
| D20 · Settings · Media models · Configure video provider | Light (`figma/screenD20ConfigureVideoProviderLight.png`) (`45:42001`) | Dark (`figma/screenD20ConfigureVideoProviderDark.png`) (`45:41525`) |
| D21 · Settings · Media models · Video configured | Light (`figma/screenD21VideoConfiguredLight.png`) (`45:40559`) | Dark (`figma/screenD21VideoConfiguredDark.png`) (`45:39008`) |
| D22 · Settings · Media models · Image details | Light (`figma/screenD22ImageModelDetailsLight.png`) (`45:40730`) | Dark (`figma/screenD22ImageModelDetailsDark.png`) (`45:39179`) |
| D23 · Settings · Media models · Audio details | Light (`figma/screenD23AudioModelDetailsLight.png`) (`45:40911`) | Dark (`figma/screenD23AudioModelDetailsDark.png`) (`45:39360`) |
| D24 · Settings · Text models · Edit Flash | Light (`figma/screenD24EditDeepSeekFlashLight.png`) (`45:41880`) | Dark (`figma/screenD24EditDeepSeekFlashDark.png`) (`45:41404`) |
| D25 · Settings · Media models · All (configured) | Light (`figma/screenD25AllMediaConfiguredLight.png`) (`45:41092`) | Dark (`figma/screenD25AllMediaConfiguredDark.png`) (`45:39541`) |
| D26 · Settings · Media models · Configure provider | Light (`figma/screenD26ConfigureMediaProviderLight.png`) (`45:42116`) | Dark (`figma/screenD26ConfigureMediaProviderDark.png`) (`45:41640`) |
| D27 · Settings · Text models · OpenRouter | Light (`figma/screenD27OpenRouterModelsLight.png`) (`49:45917`) | Dark (`figma/screenD27OpenRouterModelsDark.png`) (`49:45352`) |
| D28 · Settings · Media models · OpenAI | Light (`figma/screenD28OpenAiMediaLight.png`) (`49:46072`) | Dark (`figma/screenD28OpenAiMediaDark.png`) (`49:45507`) |
| D29 · Settings · Media models · Colab | Light (`figma/screenD29ColabMediaLight.png`) (`49:46160`) | Dark (`figma/screenD29ColabMediaDark.png`) (`49:45595`) |
| D30 · Settings · Media models · MiniMax | Light (`figma/screenD30MiniMaxMediaLight.png`) (`49:46251`) | Dark (`figma/screenD30MiniMaxMediaDark.png`) (`49:45686`) |
| D31 · Settings · Media models · Colab configured | Light (`figma/screenD31ColabConfiguredLight.png`) (`49:46339`) | Dark (`figma/screenD31ColabConfiguredDark.png`) (`49:45774`) |
| D32 · Settings · Media models · Configure Colab | Light (`figma/screenD32ConfigureColabLight.png`) (`49:47376`) | Dark (`figma/screenD32ConfigureColabDark.png`) (`49:46686`) |
| D33 · Settings · Text models · Configure OpenRouter | Light (`figma/screenD33ConfigureOpenRouterLight.png`) (`49:47484`) | Dark (`figma/screenD33ConfigureOpenRouterDark.png`) (`49:46794`) |
| D35 · Settings · Media models · Configure OpenAI | Light (`figma/screenD35ConfigureOpenAiLight.png`) (`49:47652`) | Dark (`figma/screenD35ConfigureOpenAiDark.png`) (`49:46962`) |
| D36 · Settings · Media models · Configure MiniMax | Light (`figma/screenD36ConfigureMiniMaxLight.png`) (`49:47757`) | Dark (`figma/screenD36ConfigureMiniMaxDark.png`) (`49:47067`) |
| D37 · Settings · Text models · Edit OpenRouter model | Light (`figma/screenD37EditOpenRouterModelLight.png`) (`49:48851`) | Dark (`figma/screenD37EditOpenRouterModelDark.png`) (`49:47862`) |
