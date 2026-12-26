# Openflow Shared Component Interfaces

This document specifies the unified interface conventions for shared components in `crates/ui`, each shared component's purpose and API, the theme tokens it reads, the existing helpers it replaces, and the new theme tokens with their projection to gpui-kit. Which component to use when is in [Interaction Guidelines](UX_GUIDELINES.md), visual and motion token values in [Design Language](DESIGN_LANGUAGE.md), and the rules for layout, media, common patterns, icons, and copy in [Page Layout](LAYOUT.md), [Media Presentation](MEDIA.md), [Common Patterns](PATTERNS.md), [Icons and Illustrations](ICONOGRAPHY.md), and [Copy and Formatting](WRITING.md) respectively.

## Interface Conventions

Shared components follow the shape of the gpui-kit component family: a `#[derive(IntoElement)]` struct + `new(...)` + the `Sizable` / `Disableable` / `Selectable` extension traits (`gpui-component-0.12.0/src/button/button.rs:259,573,611`). The rules below apply without exception to every component exported by `crate::design`.

| Aspect | Rule |
| --- | --- |
| Location | `crates/ui/src/design.rs` declares the module and re-exports; one component or one tightly related group per file, in `crates/ui/src/design/` (following the layout of `design/toast.rs`) |
| Shape | A `#[derive(IntoElement)]` struct with private fields implementing `RenderOnce`. Does not return a `Div`, `Stateful<Div>`, or `AnyElement` for the caller to keep styling |
| Construction | `new(id, required content…)`. Interactive components and components with motion take `id: impl Into<ElementId>` as the first argument, derived from a domain ID (`crates/ui/AGENTS.md` "Stable `ElementId`"); purely presentational components may omit the id. Constructors do not take `cx`, `window`, or `enabled` |
| Optional content | Noun methods: `.label()`, `.title()`, `.description()`, `.icon()`, `.child()` / `.children()` (implementing `ParentElement`) |
| Variants | At most one variant enum per component, named `<Component>Variant`, with `#[default]`; set only through `.variant(…)` |
| Size | Implements Kit `Sizable`; the field is `Option<Size>`, and `render` uses `style.default_size` when unset |
| Button sizing | Button and `IconButton` size projection happens in the shared layer from `SizeMetrics`, never by calling `.with_size(...)` after `action_button` or `action_button_sized`. Choose a size at construction with `action_button_sized(id, enabled, size, cx)` or `IconButton::with_size(size)`. Explicit `Size::Size(_)` keeps Kit's original handling. |
| Disabled / selected | Implements Kit `Disableable::disabled(bool)` and `Selectable::selected(bool)`. No positive `enabled` parameter |
| Callbacks | Commands: `on_click(impl Fn(&ClickEvent, &mut Window, &mut App) + 'static)`; values: `on_change(impl Fn(&T, &mut Window, &mut App) + 'static)`; only `on_confirm` and `on_cancel` are allowed otherwise. Callbacks are stored as `Rc<dyn Fn…>` |
| Theme | Read `cx.global::<AppTheme>()` only inside `render`. Colors, radii, spacing, fonts, shadows, and motion all come from `AppTheme` tokens; no literals, and no state colors composed outside the component |
| State overlays | `hover` / `active` are set only by shared components. GPUI can set `hover` only once per element (`gpui-pre-0.3.15/src/elements/div.rs:866-871`), and callers must not stack another outside the shared component |
| Style pass-through | Only layout containers (`Surface`, `PageScaffold`, `FormSection`) and `DropZone` used frameless implement `Styled`. Layout containers accept size, outer margin, and flex only. A frameless `DropZone` also accepts the single fill, border, radius and focus shadow that replace its suppressed frame; its drag-over highlight still wins over those values. No other color, border or fill overrides are allowed |
| Motion | Read `style.motion` through `crate::motion` (see below) and declare reduced-motion behavior per channel; never construct a `Duration` directly |
| Copy | Components take `SharedString` and never generate visible copy themselves; built-in component copy (such as DialogActions' "取消" (Cancel)) goes through `t!` |
| Accessibility | Icon buttons and icon-only segmented items must be given an accessible name at construction |
| Tests | Unit-test logic such as state machines and layout calculations in `#[cfg(test)] mod tests` in the same file; validate visuals with `ui_snapshot` |

The theme-reading boundary ([Design Language · Decided](DESIGN_LANGUAGE.md#decided) #11): app code reads semantic tokens only from `AppTheme`. Rule 4 of the component design rules in `crates/AGENTS.md` currently says "read through `cx.theme()`" and is revised to this convention during implementation. `cx.theme()` (gpui-kit's `Theme`) is the result that `apply_to_kit` projects from `AppTheme` and is read only by Kit components themselves; app code does not read Kit colors such as `cx.theme().info` or `cx.theme().muted_foreground`.

Kit overlay objects (`Dialog`, `AlertDialog`, `PopupMenu`) are built by Root every frame through closures and cannot be `RenderOnce`. Their shared entry is a builder struct of the same shape (`AppDialog`, `AppMenuItem`), converted to the Kit type in `build`.

### Example

```rust
#[derive(IntoElement)]
pub struct SegmentedControl<T: Clone + PartialEq + 'static> {
    id: ElementId,
    items: Vec<SegmentedItem<T>>,
    selected: T,
    size: Option<Size>,
    disabled: bool,
    on_change: Option<Rc<dyn Fn(&T, &mut Window, &mut App)>>,
}

impl<T: Clone + PartialEq + 'static> SegmentedControl<T> {
    pub fn new(id: impl Into<ElementId>, selected: T) -> Self {
        Self {
            id: id.into(),
            items: Vec::new(),
            selected,
            size: None,
            disabled: false,
            on_change: None,
        }
    }

    pub fn item(mut self, item: SegmentedItem<T>) -> Self {
        self.items.push(item);
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&T, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl<T: Clone + PartialEq + 'static> Sizable for SegmentedControl<T> {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl<T: Clone + PartialEq + 'static> Disableable for SegmentedControl<T> {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl<T: Clone + PartialEq + 'static> RenderOnce for SegmentedControl<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = self.size.unwrap_or(theme.style.default_size);
        let index = self
            .items
            .iter()
            .position(|item| item.value == self.selected)
            .unwrap_or_default() as f32;
        let indicator = motion::spring(
            (self.id.clone(), "indicator"),
            index,
            MotionSpring::Move,
            window,
            cx,
        );
        segmented_track(&theme, size, self.disabled)
            .id(self.id)
            .child(segmented_indicator(&theme, size, indicator, self.items.len()))
            .children(self.items.into_iter().map(|item| {
                segmented_segment(&theme, size, item, &self.selected, self.on_change.clone())
            }))
    }
}
```

Call surface:

```rust
SegmentedControl::new("projects-view", self.view)
    .item(SegmentedItem::icon(ProjectView::Grid, IconName::LayoutGrid, t!("projects.view.grid")))
    .item(SegmentedItem::icon(ProjectView::List, IconName::List, t!("projects.view.list")))
    .small()
    .on_change(cx.listener(|this, view, _, cx| this.set_view(*view, cx)))
```

### `crate::motion`

`crates/ui/src/motion.rs` is the only entry for shared components to access motion tokens, replacing the existing `MotionPolicy` / `MotionDuration` (`crates/ui/src/motion.rs:3-40`).

| API | Behavior |
| --- | --- |
| `enum MotionDuration { Instant, Fast, Normal, Emphasis, Slow }` | Maps `style.motion.*` |
| `enum MotionEasing { Enter, Exit, Move, Linear }` | Maps `style.motion.easing_*` |
| `enum MotionChannel { Spatial, Opacity }` | `Spatial` → `ReducedMotion::Finish`; `Opacity` → `ReducedMotion::Continue` with duration capped at `motion.fast` (`gpui-base-0.12.0/src/motion.rs:108-114`) |
| `fn transition_policy(duration, easing, channel, cx) -> Transition` | Constructs `gpui_kit::base::motion::Transition` |
| `fn transition<T: Interpolate + PartialEq + 'static>(id, target: T, duration, easing, channel, window, cx) -> T` | Wraps `gpui_kit::base::motion::transition` |
| `enum MotionSpring { Control, Move }`, `fn spring(id, target: f32, spring, window, cx) -> f32` | Wraps `gpui_kit::base::motion::spring` |
| `fn stagger_delay(index: usize, cx) -> Duration` | `min(index, stagger_max_items − 1) × stagger_step` |
| `fn allows_ambient(cx) -> bool` | `!cx.reduce_motion()` and the window is active |
| `fn mix(theme, from: Hsla, to: Hsla, factor: f32) -> Hsla` | State color transitions: composite in sRGB by a 0–1 factor, avoiding direct interpolation of `Hsla` values with different hues |

## Shared Components

### Interactive gallery checks

| Component | What to try in the gallery |
| --- | --- |
| InputField | Toggle read-only to verify the value becomes static text that Tab skips; toggle invalid, disabled and prefix to compare the frame states. |
| ComposerFrame | Toggle Focused, Tray, Toolbar and Width; confirm the single frame owns the border, radius, insets and outer focus treatment, the tray shares the frame without a second border, and the toolbar keeps its trailing action visible at 320 and 400 widths. |
| TextareaField | Toggle invalid and disabled; switch to frameless to confirm the outer field frame disappears. |
| SelectField | Toggle invalid and disabled; confirm the single outer focus ring and no double dimmed opacity. |
| SelectTrigger | Toggle Invalid, Disabled and Selected; switch Variant between Field and Ghost; set size; open the menu and confirm the chevron rotates, a label names the trigger for assistive tech, and disabled does not open. |
| NumberField | Toggle invalid and disabled; confirm the 32 px Medium field, muted suffix and accessible step buttons. |
| CheckboxField | Toggle checked, indeterminate and selected; click the label to confirm one hit area; toggle disabled. |
| SwitchField | Click the label and description; press Space; toggle disabled and check the focus ring hugs the track. |
| FilterChip | Click chips to move selection; toggle disabled; check selected and unselected token pairs. |
| ToggleChip, ToggleGroup | Toggle chips and confirm the selected state, wrapping gap, and that disabled chips do not toggle. |
| IconButton | Switch Ghost/Outline and toggle Selected and Disabled; confirm Outline keeps the raised default surface, selected uses `state.selected` + `accent.text`, disabled drops the icon to `text.muted` at 50%, loading blocks activation, and the dropdown menu opens with its accessible label. |
| Switch | Turn the switch off and toggle Disabled; confirm the neutral `border_control()` track and `surface.raised` thumb remain distinct from the on state and the dimmed disabled state. |
| DialogActions | Toggle `primary_disabled` and open AppDialog. A disabled primary with `primary_disabled_reason(Some(reason))` has a caption, a hover tooltip and a keyboard focus stop that announces the reason; check the dialog tokens and the 20/14 alert density. |
| InlineAlert | Clear Title and Detail to center the message and dismiss button. Add either to align them at the top. Select the text with the pointer; switch the tone to Danger and copy the text with the icon button. |
| MediaFrame | Use the short filmstrip thumbnail with `show_state_copy(false)`, then enable the copy and compare placeholder states. |
| SegmentedControl | Toggle `full_width` to compare a start-aligned track with equal-width segments across the parent; confirm the 38 px Medium track, 2 px item gap and exact sliding indicator. |
| Tabs | Switch Solid and Underline, toggle Menu, Icons and Disabled, select a tab, drag a tab to another position, and open the labeled overflow menu; confirm 32/36 heights, 14 px labels and independent suffixes. |
| MentionPicker | Use compact width and move through candidates. The list scrolls independently of the title and wrapping keycap footer; check the valid, ambiguous warning and invalid ReferenceChip previews and the compact inline chip row. |
| Row | Place rows over the Inset preview and toggle hover/selection; the rest state shows the parent surface with no opaque panel band. |
| FeatureRow | Change the item count: at Regular width a feature card with up to four items is featured; five items return to the regular grid. |
| Surface | Enable clipping and compare static and interactive variants. The inner radius subtracts the painted border width. |
| SimpleTable | Toggle `mono` on the Kind column. Only the font family changes. Body size and line height stay aligned across columns. |
| CountBadge | Enable RollingNumber and change the count from one digit to the capped value. The badge follows the current label width. |
| Disclosure | Toggle `bordered`. The borderless summary sits flush with its container. |
| DiffView | Toggle `Omitted lines` and `Binary file` to compare the footer and binary captions; switch size to check the code line height against the fixed-width gutter. Long lines wrap under the text column. |
| ChoiceCard | Select either style with previews visible or hidden. The unselected option uses a sunken surface and 1 px hairline; the selected option uses a 2 px accent stroke without shifting content. |
| OptionCard | Toggle Selected, Recommended, Description, Media, Image first, Missing media, Disabled and Multi. Confirm the radio or checkbox indicator, accent selection fill without content shift, image-first and leading thumbnail layouts, the compact 68 px leading thumbnail used below 420 px of option content width, and the dashed image-off placeholder tooltip. |
| HeroHeader | Toggle the subtitle and compare both variants. The subtitle uses Body at the theme’s default size. |
| NavSection | Toggle the Recent title and collapse the sidebar. Expanded titles align with the row icons. |
| PanelHeader | Toggle Back, Long title, Trailing actions and Width; confirm the back control aligns with the title, the title truncates with the full tooltip, and the trailing action group stays fully visible at Narrow 320. |

Each component lists the tokens it reads, its states and motion, and the existing code it consolidates. Replaced functions are deleted after migration.

### Surfaces and Layout

#### Surface

| Item | Content |
| --- | --- |
| Purpose | All cards, inset areas, floating toolbars, and overlay frames |
| API | `Surface::new().variant(SurfaceVariant::{Card, Inset, Raised, Floating, Overlay})` + `.interactive(id)` (returns `InteractiveSurface`, supporting `on_click`, `Selectable`, `Disableable`) + `ParentElement` + `Styled` (layout only) |
| Tokens | `surface.panel/sunken/raised`, `border.default`, `border.strong()`, `radius.card` / `radius.md` / `radius.overlay`, `shadow(Elevation::{Node, Popover, Overlay})`, `floating_shadow()`, `style.space.panel_padding` |
| States | Paint the shadow on the outer surface and clip children inside the rounded inner surface. Interactive cards strengthen the border on hover and use an outset focus ring. |
| Replaces | `design.rs:438` `settings_card`, `design.rs:544` `raised_surface`, `agent/cards.rs:137` `status_card`, `home/projects.rs:734` card body and `:691` `project_card_button`, `home/assets.rs:1102` card body, `shell/command_palette.rs:890-905` panel frame, `canvas/panel.rs:829` toolbar and `:928` zoom bar frame, `canvas/panel.rs:1535` add-node panel frame, `home/home.rs:1040-1056` hint card |

#### ComposerFrame

| Item | Content |
| --- | --- |
| Purpose | Presentational single-surface frame for an AI chat or prompt composer: it owns the boundary, rounded corners, focus treatment and insets shared by the editable content, an optional reference or attachment tray and a toolbar |
| API | `ComposerFrame::new(id).focused(bool).tray(impl IntoElement).toolbar(impl IntoElement)` + `ParentElement` for the editable content |
| Tokens | `surface.sunken`, `border_control()` resting stroke, `border_strong()` hover, `border.focus` + `composer_focus_shadow(surface.panel)` outer focus treatment, `radius.md`, `space.field_detail_gap` frame inset and slot gap, `space.control_padding_x` content inset so the text and padded toolbar controls share one start edge |
| States and layout | No draft state; the caller owns content, measured height and scroll ownership. The tray sits inside the frame above the content with no nested field border, and the toolbar sits below it. Body cards, inputs and mentions keep their own roles and contrast; the content inset leaves room for child focus rings and the outer focus glow stays unclipped |
| Replaces | The local input frame in `crates/ui/src/agent/composer.rs` |

#### PageScaffold

| Item | Content |
| --- | --- |
| Purpose | Skeleton for all routes except home: header, optional tool row, content column, optional footer |
| API | `PageScaffold::new(id).title(…).count(…).description(…).back(label, on_click).actions(…).toolbar(…).width(PageWidth::{Reading, Wide, Browse, Full}).scrollable(bool).child(…)`; E3 pages use `.hero(HeroHeader)` instead of the standard header |
| Tokens | `style.layout.page_padding_*`, `reading_width`, `wide_width`, `section_gap`; `TypographyRole::PageTitle`, `Body` |
| Rules | Header buttons are vertically centered with the title; the right edge of header actions aligns with the right edge of the content column; the content area scrolls vertically to the window bottom and the header does not scroll, with `page_padding_bottom` inside the scrolling content; the footer hint sticks to the bottom of the content area. `PageWidth::Reading` is left-aligned (`centered() == false`), `Wide`/`Browse` center (`centered() == true`), and `Full` has no cap. `.scrollable(false)` gives the body the full remaining height without a page scroll container, for routes such as Logs & diagnostics whose table owns the only vertical scroll |
| Replaces | `settings.rs:24` `page_header`, `settings.rs:22` `SETTINGS_COLUMN_MAX_WIDTH`, page padding and widths in `home/home.rs:1490`, `home/projects.rs:1191`, `home/plugins.rs:36`, `home/assets.rs:1612`, `settings/shell_and_general.rs:1699` |

#### SectionHeader

| Item | Content |
| --- | --- |
| Purpose | Card headers, page section titles ("快速开始" (Quick start), "继续创作" (Continue creating)), form group titles |
| API | `SectionHeader::new(title).description(…).trailing(…)` |
| Tokens | `TypographyRole::SectionTitle`, `Body`; `text.primary/secondary` |
| Replaces | `settings.rs:54` `card_header`; hand-written section titles on home, the AI panel, and document headers |

#### PanelHeader

| Item | Content |
| --- | --- |
| Purpose | Compact header for side panels and full-panel views: Assistant conversation, Conversation history and Workspace search |
| API | `PanelHeader::new(title_id).back(id, label, on_click).title(…).title_tooltip(…).editor(…).trailing(…)` |
| Tokens | `style.layout.panel_header_height` 44, `panel_header_padding_x` 12, `panel_header_gap` 8; `style.border.width` with `border.subtle`; `TypographyRole::PanelTitle`; `style.space.field_detail_gap` between trailing actions |
| States and layout | The header stretches across the panel and never shrinks; it has no motion of its own. Optional `.back(…)` renders the leading back `IconButton` with its supplied ID, accessible label and handler. The title fills the middle slot, truncates with an ellipsis and carries a Tooltip naming the full title; `.title_tooltip(…)` supplies a longer name when the visible heading is short, such as `History` / `历史` with `Conversation history` / `会话历史`. `.editor(…)` replaces the title with an inline edit control such as the Assistant rename input while keeping the same slot, and `title_id` remains the tooltip element ID. `.trailing(…)` appends children to one nonshrinking action group, so the title truncates before any action; buttons keep their own IDs, focus, hover, menus and accessibility names |
| Used by | `crates/ui/src/agent/panel.rs`, `crates/ui/src/agent/history_and_auto.rs`, `crates/ui/src/workspace/search.rs` |

#### FloatingToolbar

| Item | Content |
| --- | --- |
| Purpose | Canvas toolbar, zoom bar, RunBar, asset viewer toolbar |
| API | `FloatingToolbar::new(id).min_width(impl Into<Pixels>).child(…)`; groups use `ToolbarSeparator` |
| Tokens | `Surface` Floating variant with `radius.md` and 1 px border; `layout.floating_toolbar_height` 44, `layout.floating_toolbar_padding_x` 4, `layout.floating_toolbar_gap` 2; `layout.zoom_bar_min_width` 166 for ZoomBar; `ToolbarSeparator` uses `size_metrics(size).button_height` |
| Rules | Children lay out on one centered row and fill the toolbar height; `.min_width` applies to the Surface so the ZoomBar never shrinks below 166 px |
| Replaces | `canvas/panel.rs:829`, `:928`; `canvas/panel.rs:1695` `tool_button` changed to `IconButton`; `toolbar_button` in `home/asset_viewer.rs` |

#### Canvas and NodeGraph

| Item | Content |
| --- | --- |
| Controls | Fit frames the graph. 100% preserves the world point at the viewport center. The bottom-right MiniMap hides when all nodes fit and jumps on click. Drag and wheel input take effect immediately. |
| Focus | Reference jumps and diagnostics select a node and center its bounds. The target receives one fading `accent_glow()` on arrival. |
| Motion | Set `GraphConfig.viewport_duration` to `motion.normal` and `viewport_easing` to `easing_move`. The controller interpolates the world center and logarithmic zoom. Reduced motion, an inactive window or zero duration skips the animation. |
| Persistence | Apply `ViewportPreview` to the displayed viewport only. Save `ViewportChanged` on arrival or at the current position when input interrupts the transition. |

#### HeroHeader

| Item | Content |
| --- | --- |
| Purpose | Hero area of E3 pages: home greeting, welcome page first step, empty project |
| API | `HeroHeader::new(id, title).subtitle(…).art(Option<GenerativeArt>).wash(bool).child(…)` (`child` holds the input or primary action) |
| Tokens | `TypographyRole::Display` or `Hero`; `hero_atmosphere()`; under Short height only the `Display` title drops to `PageTitle`, while `Hero` stays `Hero` ([Page Layout · Height Classes](LAYOUT.md#height-classes)) |
| Rules | One per screen; counts toward the expressive element budget ([Design Language · Expressiveness Tiers](DESIGN_LANGUAGE.md#expressiveness-tiers)); the first-reveal motion plays only the first time it appears in a session. The Home greeting does not call `.wash(true)`; its E3 expression comes from the `Display` greeting, and the page uses the solid `home_background()` canvas |
| Replaces | `home/home.rs` greeting area, `home/welcome.rs` title area |

#### FilterBar and SelectionBar

| Item | Content |
| --- | --- |
| Purpose | Search, filtering, sorting, and view switching below browse page headers; replaced by a bulk action bar in multi-select |
| API | `FilterBar::new(id).search(SearchField).filters(…).sort(…).view(SegmentedControl).active_tags(Vec<Tag>, on_clear)`; `SelectionBar::new(id, count).on_clear(…).actions(…).danger(…)` |
| Tokens | Height 48; `style.space.control_gap`; Tag row gap 8 |
| Rules | [Page Layout · Toolbars](LAYOUT.md#toolbars), [Common Patterns · Multi-Selection and Bulk Actions](PATTERNS.md#multi-selection-and-bulk-actions) |
| Replaces | `home/assets.rs:968` `render_toolbar`, the tool row in `home/projects.rs` |

#### AppSplit

| Item | Content |
| --- | --- |
| Purpose | Resizable splits: workspace three columns, asset details column, canvas / document split |
| API | `AppSplit::horizontal(id, state: &Entity<ResizableState>).panel(SplitPanel::new(key).default(px).range(min..max).collapsed(bool).priority(u8))` |
| Behavior | Wraps Kit `h_resizable` / `resizable_panel` (`gpui-base-0.12.0/src/resizable/panel.rs:277-303`); double-clicking the divider restores the default; debounced 500 ms persistence after release; when space is insufficient, panels yield by `priority`, with a guaranteed minimum width for the main area |
| Logic and tests | The yield calculation follows and generalizes `workspace/workspace.rs:1079` `fit_side_panels`, keeping its unit tests |
| Replaces | Column assembly in `workspace/workspace.rs:1009-1060` |

#### OverlayPanel

| Item | Content |
| --- | --- |
| Purpose | Side panels manually opened under Compact after being collapsed to yield, and the asset details column |
| API | `OverlayPanel::new(id, side: Side).width(px).present(bool).header(OverlayHeader::{Close, Title(title), None}).header_meta(…).header_trailing(…).elevated(bool).padded(bool).on_dismiss(…).child(…)` |
| Tokens | Default: `surface.panel`, `border.default`, `shadow(Elevation::Panel)`; `elevated(true)`: `surface.raised`, `floating_shadow(Elevation::Popover)`; header and body use `style.space.panel_padding`, `style.space.control_gap` and `style.space.section_gap`; the title divider uses `border.subtle` at `style.border.divider_width`; enter with `motion.normal` and `easing_enter`, exit with `motion.fast` and `easing_exit`; displacement uses `distance_medium`. Known limitation: no restrained elevation token exists between Panel and Overlay, so `elevated(true)` reads the Popover level, the closest visible shadow. |
| Behavior | `Close` is the default and shows only the close control. `Title` puts the title, optional muted meta text and trailing actions beside the close control on one row above a full-bleed `border.subtle` divider; the title truncates before the meta, trailing actions and close control. `None` renders no overlay header or close control. The body defaults to `panel_padding` and `section_gap`. Use `.padded(false)` when the child supplies both. Reversals continue from the sampled offset and opacity. Reduced motion applies the offset immediately and caps the fade at `motion.fast`. The caller keeps the departing content until the exit finishes. |
| Rules | The panel overlays the main area. Esc, the close button, and outside clicks dismiss it and restore trigger focus. Asset detail overlays and anchored reference details share one active detail surface per window. Opening either dismisses the previous one without moving focus away from the new surface. The wide asset details split remains inline. |

#### ScrollRegion

| Item | Content |
| --- | --- |
| Purpose | Main scroll container for pages and panels: shows a hairline under the fixed header after scrolling, a divider above the fixed footer, and saves and restores scroll position |
| API | `ScrollRegion::new(id).restore_key(…).scroll_handle(ScrollHandle).header_edge(bool).footer_edge(bool).scrollbar(bool).child(…)` |
| Behavior | A caller-owned `ScrollHandle` can call `scroll_to_item(index)` to bring the matching direct child into view; the region tracks each child wrapper so lists pass rows as separate children. |
| Tokens | `border.hairline`, `border.subtle` |

#### FeatureRow and HorizontalScroller

| Item | Content |
| --- | --- |
| Purpose | Feature rows that break the default grid (a 2 × 2 feature with up to four small cards) and horizontally scrolling rows |
| API | `FeatureRow::new(id).feature(…).items(Vec<…>)`; `HorizontalScroller::new(id).item_width(px).fade_color(Hsla).children(…)` (**NEW** `.fade_color`) |
| Implementation | `grid_cols(4)` + `col_span(2)` / `row_span(2)` (`gpui-pre-0.3.15/src/styled.rs:752`, `:836`, `:878`); 24-wide fade masks on both ends of horizontal rows. The fade color defaults to `surface.canvas`; `.fade_color(Hsla)` sets it to the containing surface, such as `AppTheme::home_background()` for the Compact Home row, so the masks disappear into the backdrop |
| Rules | `resolve_grid` uses only `WindowClass`, `has_feature` and `item_count`: Compact uses 2 regular columns; non-Compact with a feature and 0 items uses 1 column; non-Compact with a feature and ≤ 4 items uses `Featured`; otherwise regular columns = `(items + feature).clamp(2, 4)`. There is no measured-width threshold. Home uses a horizontal scroller for Continue creating under Compact. Projects always uses a uniform grid. |

### Buttons and Controls

Buttons use Kit `Button` primitives (`Button::new(id).primary()` / `.outline()` / `.ghost()` / `.danger()` / `.danger().outline()` / `.link()`); appearance is decided by `apply_to_kit`. Shared helpers own state and size projection:

| Helper | Behavior |
| --- | --- |
| `action_button(id, enabled, cx)` | Returns `ActionButton`, an enabled or disabled button at `style.default_size` (Medium) with focus handling, disabled text color, and box metrics projected when rendered |
| `action_button_sized(id, enabled, size, cx)` | Same pipeline at an explicit `Size`; use it instead of `.with_size(...)` after `action_button` |
| `button_state(button, enabled, loading, cx)` | Adds disabled, loading, focus, clickable, and text-color states to an already projected raw `Button`; it does not project size |
| `link_button(id, enabled, cx)` | Link variant projected without box height, padding, or text-size overrides |
| `IconButton` | Projects its selected size inside `render`; `IconButtonVariant::Ghost` uses the Ghost variant, `IconButtonVariant::Outline` keeps the default Kit variant, selected uses `state.selected` with `accent.text`, and disabled icons use `text.muted` at 50% |

Size projection passes `Size::Size(metrics.icon / 0.75)` to Kit so the icon size equals `metrics.icon`, and sets height, horizontal padding, and text size from `SizeMetrics`. Medium is exact (32 high, 14 px label, 16 px icon); Small keeps height 28 and icon 14 while Kit's label remains 14 px. An icon-only `ActionButton` (an `.icon(...)` with no `.label(...)` or children) clears horizontal padding and uses `width = height` for its size with the icon centered, so it is square; pure icon controls should still use `IconButton` where its variants fit. Disabling uses `Disableable::disabled`, with no additional `opacity(disabled_opacity)`.

#### IconButton

| Item | Content |
| --- | --- |
| Purpose | Icon-only buttons: toolbars, row-end actions, close |
| API | `IconButton::new(id, icon: IconName, label: SharedString)`, `.variant(IconButtonVariant::{Ghost, Outline})`, `.with_size(Size)`, `.selected()`, `.loading(bool)`, `.toggled(bool)`, `.tooltip(impl Into<SharedString>)`, `.shortcut(&dyn Action)`, `.shortcut_in(&dyn Action, context)` for a binding scoped to a key context, `.track_focus(&FocusHandle)`, `.confirming(icon).on_click(handler)`, `.dropdown_menu(builder)`, `.on_open_change(handler)`. For async actions, use `.on_click_with_confirmation(icon, handler)` and call `confirmation.confirm(window, cx)` on success. `Ghost` uses Kit Ghost; `Outline` keeps the default Kit raised surface and border instead of calling `.outline()`; selected keeps the semantic selected flag and paints `state.selected` with `accent.text`; disabled paints the icon `text.muted` at 50% opacity. |
| Tokens | `style.default_size` when unset; `size_metrics(size).button_height` / `icon`; `state.selected` / `accent.text` for selected; `text.muted` at 50% opacity for disabled icons; state overlays per the interaction guidelines |
| Motion | Tactile press removes the Control shadow and scales the icon to 0.94, returning with `motion.fast`; Reduced Motion keeps only the shadow change. The confirmation icon swaps with scale and opacity over `motion.fast`, each confirmation restarts `motion.confirm_hold`, and unmounting the button cancels its timer. |
| Replaces | The removed legacy icon-button and `clickable` helpers (cursor is the default arrow) and `canvas/panel.rs:1695` `tool_button` |

#### MultiStateButton

| Item | Content |
| --- | --- |
| Purpose | One button carrying idle → running → done / failed |
| API | `MultiStateButton::new(id, state: ActionState)`; `ActionState::{Idle, Running { progress: Option<f32> }, Done, Failed}`; `.label(ActionState, SharedString)`, `.variant(ButtonVariant)`, `on_click` (triggers the action when idle, cancels while running) |
| Tokens | Kit button tokens with shared `SizeMetrics` button height, horizontal padding, and label size; `motion.emphasis`, `motion.fast`, `motion.confirm_hold` |
| Logic and tests | The state transition table and the "reset after completion" timer are pure functions with unit tests: repeated clicks do not stack timers; failure returns to the idle width and keeps the failure label |
| Replaces | The individual loading handling in the RunBar run button, AI Composer send button, export diagnostics bundle button, and "fetch models" button; `design.rs:38` `button_state` |

#### HoldToConfirmButton

| Item | Content |
| --- | --- |
| Purpose | Undoable bulk destructive actions |
| API | `HoldToConfirmButton::new(id, label)`, `.icon(icon)`, `on_confirm`, `on_cancel` |
| Tokens | `status.danger`, `danger_surface()`, `motion.hold`, `spring_control`, `motion.confirm_hold` |
| Logic and tests | Unit-test the `HoldProgress` state machine (press time, release, Esc, losing focus): it triggers only after the full `motion.hold` and only once; releasing early does not trigger; under reduced motion the full hold duration is still required |

#### SegmentedControl

| Item | Content |
| --- | --- |
| Purpose | 2–4 mutually exclusive options; view switching |
| API | `SegmentedItem::text(value, label)` and `SegmentedItem::icon(value, icon, label)` accept labels. Use `.full_width(true)` for equal segments across the available width. |
| Tokens | Track `radius.md`, `surface.sunken` + 1 px `border.hairline()`, padding 2 (`border.width × 2`), border 1 and item gap 2 (`border.width × 2`); item height `size_metrics(size).tab_height` (20/28/32/36), track height = item height + 2 × (padding + border) = 26/34/38/42; item `radius.sm`; selected item `surface.raised` tinted by `state.selected` + `border.control_width` hairline + `Elevation::Control` + `text.primary` 500; unselected `text.secondary`; hover `state.hover`; active `state.pressed`; inset focus ring; `icon` uses `metrics.icon`; disabled applies `disabled_opacity()` once |
| Measurement and motion | Equal-width/full-width indicator uses the measured content width (`on_prepaint`, keyed state) so its left is the slot start and its width is the slot minus the item gap exactly; position uses `spring_move`, and unequal items switch immediately |
| Replaces | `settings.rs:115` `segmented`, `home/home.rs:1240` activity segmented, `workspace/workspace.rs:924` mode segmented, `home/projects.rs:648` view switch |

#### Tabs

| Item | Content |
| --- | --- |
| Purpose | Solid rounded document/panel tabs and underline sibling-content tabs, with optional labeled overflow menu |
| API | `Tabs::new(id).variant(TabsVariant::{Solid, Underline}).item(TabItem::new(label).icon(…).tooltip(…).suffix(…).closable(id, label, handler).modified(bool).disabled(bool).on_click(…)).selected_index(Option<usize>).prefix(…).suffix(…).max_width(…).menu(bool).menu_label(…).on_select(handler).context_menu(builder).on_reorder(handler)` |
| Layout and tokens | Heights are set from tokens at the fixed theme default size (`Medium`) and scaled with the interface. Solid is drawn on `gpui_kit::base` `Tabs`/`Tab`, because Kit's `Tab` variant fixes square corners and side-only borders on the selected tab: `metrics.tab_height` (32), `radius.md`, `surface.panel` strip with a 1 px `border.subtle` bottom divider, `layout.workspace_tab_strip_gap` (4) between tabs, `space.control_padding_x` side padding. The selected tab is `surface.raised` with a full `border.default` stroke, `Elevation::Control` and `text.primary`; the others have no fill, `text.secondary`, and `state.hover` + `text.primary` on hover. Underline wraps Kit `TabBar`/`Tab` and uses `metrics.tab_underline_height` (36), 2 px `accent.default` selected underline, 1 px bottom divider, `text.primary` selected and `text.secondary` otherwise. Labels are explicit `TypographyRole::Button` 14/20 500 children with `aria_label` on the tab (never `Tab::label` for visible text); icons use `metrics.icon` (16); disabled uses `disabled_opacity()`. Kit paints the Underline divider from its projected `border.default` |
| Close button and unsaved dot | `closable` adds a Small Ghost close button in `text.muted`. It stays visible on the selected tab and appears on hover or keyboard focus elsewhere; its slot is always reserved, so tab widths never change. `modified(true)` shows a warning `StatusDot` in that slot until the tab is hovered or the button is focused. `tooltip` sits on the icon and label, not on the close button |
| Overflow menu | `menu(true)` renders a trailing Small Ghost button with `Concept::More`, accessible label and tooltip from `menu_label` (default localized `design.tabs.more`); it opens a `PopupMenu` listing every item with selected checks and disabled state and invoking item `on_click` or `on_select`. It never renders an unlabeled caret. The strip measures its available width and each tab's full width through `on_prepaint`; only tabs that fit completely are rendered, and tabs that do not fit stay whole in the More menu instead of being clipped mid-glyph |
| Interactions | `context_menu(index, menu, window, cx)` receives the original item index; suffixes and close buttons stay independent of the label, and closing never selects the tab; `on_select(index)` runs on non-middle clicks, while `TabItem::on_click` receives the full event (including middle click) |
| Reordering | `on_reorder(from, to)` makes enabled tabs draggable; `to` is the index the tab takes after the move, and both use original item indexes even when some tabs are in the overflow menu. The preview is the shared `DragPreview` with the tab label, and a 2 px `accent.default` line marks the landing edge. It replaces Kit `TabBar::on_reorder`, whose preview reads `Tab::label` and would be blank here. Pair it with Move left / Move right menu items |
| Migration | Workspace document tabs and right panel tabs, file-tree tabs, inspector variant tabs and creative-studio drawer tabs all use `Tabs`; no screen keeps a local tab helper |

#### Form and Selection Controls

All controls below read `cx.global::<AppTheme>()` only, implement `Sizable` with an `Option<Size>`, `Disableable`, and layout-only `Styled` (applying `surface::layout_style` so callers keep `w_full`, `flex_1`, `w`, and similar layout methods). Field frames share one helper: resting 1 px `border_control()` stroke in both styles, `border_strong()` hover stroke, `focus_ring(Inset, surface.sunken)` focus shadow with no second outline, `status.danger` 1 px invalid stroke with `Field` error text, and disabled `state_layer(surface.sunken, Hover)` background with no stroke and muted text.

| Component | API | Tokens | Rules and limitations |
| --- | --- | --- | --- |
| `InputField` | `InputField::new(&Entity<InputState>)`, `InputField::read_only_value(text)`, `.invalid(bool)`, `.read_only(bool)`, `.aria_label(…)`, `.cleanable(bool)`, `.prefix(impl IntoElement)`, `.suffix(impl IntoElement)`, `.end_aligned(bool)`, `Sizable`, `Disableable`, `Styled` | `size_metrics(size).input_height` / `input_padding_x`, `radius.md`, `TypographyRole::Control`, `surface.sunken`, `border_control()`, `border_strong()`, `status.danger`, inset focus ring, `text.primary` / `text.muted` | Wraps Kit `Input` with `appearance(false).bordered(false).focus_ring(false)` so the shared frame owns every state. `read_only` and `read_only_value` render static `Role::Label` text with no frame, border, background, click or focus stop; empty values show a muted em dash. `prefix` and `suffix` sit inside the single field frame next to the editable value. `end_aligned` aligns static values to the end. |
| `TextareaField` | `TextareaField::new(&Entity<TextareaState>)`, `.invalid(bool)`, `.frameless(bool)`, `Sizable`, `Disableable`, `Styled` | Shared frame tokens; `space.control_gap` vertical padding, `input_padding_x` horizontal padding, `TypographyRole::Multiline` | `frameless(true)` suppresses the field's own background, border, focus shadow and padding for use inside the Home composer `DropZone`. Kit `Textarea` has no public `focus_ring` setter; `appearance(false).bordered(false)` already disables its internal focus border and ring. |
| `SelectField<D>` | `SelectField::new(&Entity<SelectState<D>>)`, `.invalid(bool)`, `.placeholder(…)`, `.accessibility_label(…)`, `.cleanable(bool)`, `Sizable`, `Disableable`, `Styled`, where `D: SelectDelegate + 'static` and `<D::Item as SelectItem>::Value: PartialEq + Clone` | Shared frame tokens; Kit `Select` projected to `Size::Size(metrics.icon / 0.75)` with `appearance(false)` and `focus_ring(false)` | The outer frame owns the single focus ring, invalid border, hover stroke and disabled fill, avoiding Kit's inner border, double focus ring and doubled disabled opacity. Known limitation: `SelectState` does not expose its open state, so the trailing chevron stays static while the menu is open; Kit `Select` has no invalid state, so `Field` supplies error text and the wrapper border supplies the danger stroke. |
| `SelectTrigger` | `SelectTrigger::new(id)`, `.variant(SelectTriggerVariant::{Field, Ghost})`, `.label(…)`, `.placeholder(…)`, `.icon(…)`, `.invalid(bool)`, `.accessibility_label(…)`, `.tooltip(…)`, `Sizable`, `Disableable`, `Selectable`, `Styled`, `InteractiveElement`, `DropdownMenu`, `IntoElement` | `Field` (default): shared field frame at `metrics.input_height` / `input_padding_x` / `radius.md` with `TypographyRole::Control`, `border_control()` rest, `border_strong()` hover, inset focus ring, `status.danger` invalid, disabled fill and no stroke, selected/open `state.selected` and `accent.text`. `Ghost`: no frame or stroke, `metrics.button_height` / `button_padding_x` with `TypographyRole::Button` medium label in `text.primary`, transparent rest with `state.hover` / `state.pressed` background, selected/open `state.selected` keeping `text.primary`, outset focus ring on `surface.panel`, `disabled_opacity()` when disabled. Both: leading icon and trailing `ChevronDown` at `metrics.icon`; chevron rotates to 180 degrees through `motion::transition` | Built on the gpui-kit base `Button` primitive with the gpui-kit dropdown menu. Label or placeholder truncates on one line while the trailing chevron stays visible; `Ghost` labels use `min_w_0` so bounded title-bar triggers shrink cleanly. Accessibility label falls back to the visible label or placeholder; disabled blocks opening. |
| `NumberField` | `NumberField::new(&Entity<InputState>)`, `.suffix(…)`, `.invalid(bool)`, `.aria_label(…)`, `Sizable`, `Disableable`, `Styled` | Shared frame tokens; `TypographyRole::Control` input, muted `TypographyRole::Caption` suffix, `size_metrics(size).icon` step icons, square step bounds equal to the inner field height (`input_height − 2 × border.width`), `design.number.decrease` / `design.number.increase` accessibility labels | Built from the gpui-kit base `NumberInput` primitive with explicit localized step buttons because the component wrapper hardcodes Kit labels and cannot size its buttons from `SizeMetrics`. Disabled blocks focus and uses the shared disabled frame. |
| `CheckboxField` | `CheckboxField::new(id, checked)`, `.label(…)`, `.indeterminate(bool)`, `.accessibility_label(…)`, `.on_change(impl Fn(&bool, &mut Window, &mut App))`, `Sizable`, `Disableable`, `Selectable` | `size_metrics(size).checkbox` indicator, `radius.xs`, icon `checkbox − 4`, `size_metrics(size).gap`, `button_height` minimum hit height; off `surface.sunken` + `border.default`, hover `border_strong()`, on/mixed `accent.default` + `text.on_accent` check/minus | Built on the gpui-kit base `Checkbox`, `CheckboxState` and `CheckboxIndicator` primitives so the indicator uses exact size metrics instead of Kit's rem geometry. The whole label and indicator row is one clickable, keyboard-focusable hit area with minimum height `button_height`; unlabeled fields are a square `button_height` hit target. Focus ring is outset `border.focus`; disabled uses `disabled_opacity()` once. Space and Enter activation stay with the base primitive. |
| `SwitchField` | `SwitchField::new(id, checked)`, `.label(…)`, `.description(…)`, `.divider(bool)`, `.accessibility_label(…)`, `.on_change(impl Fn(&bool, &mut Window, &mut App))`, `Sizable`, `Disableable`, `Selectable` | `size_metrics(size).switch_width` × `switch_height`, thumb `switch_height − 4`, pill `radius.full`, 2 px inset, `border_control()` off track, `button_height` row minimum, `space.row_padding_y` divider padding, `border.hairline()` divider, `disabled_opacity()` | Built on the gpui-kit base `Switch`, `SwitchTrack` and `SwitchThumb` primitives. Off track uses `border_control()` for both the track stroke and fill with a `surface.raised` thumb; on track uses `accent.default` with a `text.on_accent` thumb. Thumb travel uses `spring_control` through `crate::motion`, so reduced motion snaps. The whole row toggles, including label and description; the labeled focus ring hugs the track and the label-free ring hugs the row; disabled uses `disabled_opacity()` once. |
| `FilterChip` | `FilterChip::new(id, label)`, `.selected(bool)`, `.leading(impl IntoElement)`, `.icon(impl Into<Icon>)`, `.on_click(impl Fn(&ClickEvent, &mut Window, &mut App))`, `Sizable`, `Disableable`, `Selectable` | `button_height`, `button_padding_x`, `radius.full`, 1 px border, `TypographyRole::Control`, `gap`; selected `accent.subtle` / `accent.default` / `text.primary`, unselected `surface.raised` / `border.subtle` / `text.secondary`; hover and active `state_layer`; outset focus ring | Built on the gpui-kit base `Button` primitive with the arrow cursor and toggled aria state. Disabled uses `disabled_opacity()` once. Leading dot or icon slots share `gap` with the label. |
| `ToggleChip`, `ToggleGroup` | `ToggleChip::new(id, label)`, `.selected(bool)`, `.icon(…)`, `.on_change(impl Fn(bool, &mut Window, &mut App))`, `Sizable`, `Disableable`, `Selectable`; `ToggleGroup::new().child(…)` plus `ParentElement` | Same chip geometry with rectangular `radius.md`; selected `state.selected` background, `accent.default` border and `text.primary`; unselected `surface.raised` / `border.subtle` / `text.secondary`; `space.control_gap` wrap gap | Built on the gpui-kit base `Toggle` primitive: role `Button`, `aria_toggled`, pointer and keyboard activation toggle `!selected`. `ToggleGroup` wraps children in a flex-wrap row with `space.control_gap`. |

#### Command Keycaps

Command rows and footer hints share Kit `Kbd` styling through `design::controls::shortcut_keycap` (re-exported as `design::shortcut_keycap`): `TypographyRole::Shortcut` at the default size, `text.primary`, `space.control_padding_x` horizontal padding, `border.width` vertical padding, `radius.xs`, `border.default`, `surface.raised`. Follow the [keycap tokens](DESIGN_SPEC.md#keycap-tokens).

#### SearchField

| Item | Content |
| --- | --- |
| Purpose | Page tool rows, panel filtering, in-menu search |
| API | `SearchField::new(&Entity<InputState>)`, `.placeholder()`, `Sizable` |
| Tokens | Kit Input + leading `IconName::Search`; height matches controls in the same row |
| Replaces | `home/projects.rs` filter row search, `home/assets.rs:968` search, `workspace/file_tree.rs` filter box, `canvas/panel.rs` add-node search |

#### MentionPicker, MentionState and ReferenceChip

`MentionPicker::new(id, &MentionState)` renders the `@` reference completion for the document, prompt and Assistant editors: a virtualized `uniform_list` of up to `MENTION_LIMIT` (200) name-first candidates inside a max-height container (40% of the viewport), the selected candidate's preview, a back button and clickable breadcrumb when drilled into a parent or selector, trailing child-count drill buttons, and a wrapping keycap footer with `Caption` labels grouped by `·`: `↑↓` preview, `/` `→` expand, `#` selector, Enter insert, Esc close and `←` back chosen from the candidate state (`doc.mention.hint.{preview,expand,selector,insert,close,back}`). Group headers are non-selectable rows. When results hit `MENTION_LIMIT`, the list ends with a non-selectable localized “More results, keep typing to narrow down” row. Up and Down keep the selection scrolled into view; PageUp and PageDown move by one visible page; Home and End jump to the first and last candidate. Matched label characters use the result match highlight style (`TypographyRole::Control` weight 500 and `text.primary`, remaining text `text.secondary`, no background highlight) from the reported char ranges; pinyin-only matches show a small localized Pinyin tag instead of label ranges. “This canvas” image candidates and description-only items flow through the same virtualized list, scrolling, highlighting and pinyin tag. `MentionState` owns the candidate list up to the limit, selection wrap, acceptance range, breadcrumb, step-back navigation, Escape restore for reopened closed chips, and the gated `@{address/` and `@{address#` refinements; `completion(snapshot, source, cursor)` and `completion_with_recency(snapshot, source, cursor, recency)` turn the project snapshot into enriched candidates through `project_model::complete`. The host keeps the state, calls `refresh_with_navigation` after each edit, applies an `MentionAcceptance` with `apply_mention`, and records accepted canonical addresses in the per-project in-memory session recency list that the picker passes back into completion. Generation prompt hosts drop document and section candidates through `without_document_references`; documents and the Assistant keep them, and prompt-help validation rejects document and section references in prompt proposals. The picker reads `surface.raised`, `border.default`, `radius.md`, `space.*` and the popover elevation.

`ReferenceChip::new(id, label, accessibility_label, category)` is the read-only chip used in Assistant replies and other reference rows. It shows the category icon and label, exposes the accessible name, and accepts `.preview(...)` for a tooltip, `.warning(bool)` for ambiguous references, `.invalid(bool)` for unresolved references, `.on_click(...)` for a preview action and `.inline()` for the compact running-text variant used in Markdown replies and structured question prompts, option labels and descriptions while keeping fenced and inline code literal. The compact variant uses body text size with reduced vertical padding and icon size so lines with and without chips share the paragraph pitch and the label baseline matches surrounding text; its horizontal gap comes from `space.field_detail_gap`, existing adjacent whitespace or punctuation is not doubled, and opening punctuation before or closing punctuation after a chip hugs it. Clickable chips accept keyboard focus and activate on `Enter` or `Space`. A warning chip renders the `status.warning` status icon and warning label text; an invalid chip renders the `status.danger` `CircleAlert` icon and danger label text, keeps or generates an invalid accessible label, and falls back to an invalid tooltip preview. Chips wrap onto new lines, never shrink below the icon plus a readable minimum label width, truncate long labels in the middle with an ellipsis so the head and selector suffix stay visible, and keep the full text in the tooltip. `reference_catalog(snapshot)` builds the chip catalog from the semantic snapshot, `reference_catalog_for(snapshot, sources)` adds the selector labels and broken states of the references in an edited buffer, and `reference_chips(id_prefix, sources, snapshot, scope, on_click)` renders a wrapping row with previews. It resolves each source first in the active `scope` (so global entities still resolve from a canvas), then falls back to a unique matching local node on another canvas with a `canvas / label` prefix and the canvas named in the preview, marks matches on several canvases as ambiguous warnings with the address as label and a canvas-list preview, and marks missing targets invalid. `resolve_reference_chip(snapshot, scope, source)` exposes the same resolution and `locate_scope` for callers, and the click handler receives the resolved scope and ambiguous canvas list.

#### ReferenceDetails, ReferenceDetailsState and ReferenceDetailsPanel

`ReferenceDetails` is the anchored reference picker an editor opens for a reference Chip. `ReferenceDetails::open(source, anchor, window, cx)` accepts a `ReferenceAnchor`: editors pass `editor.track_reference(source)` so `ReferenceAnchor::tracking` follows the Chip's painted bounds from `rich_text::ReferenceBounds`, while the gallery and tests use `ReferenceAnchor::at` for a fixed point. The picker reads the bounds during prepaint, places itself below the Chip, flips above when the lower edge has no room and clamps inside the window with an 8 px margin, so scrolling, resizing and relayout move it with the Chip without a frame of lag. It focuses the popover and emits `ReferenceDetailsEvent::Jump { source }` for the jump action (Enter while no field is active, Cmd/Ctrl+Enter from any field, or the visible button), `Edit { source, replacement }` when a variant, media or selector choice is confirmed, `Dismissed { source, restore_focus }` when Escape or a click outside closes it, or `AnchorLost { source }` when the Chip scrolls fully out of view or leaves the document. The host subscribes, navigates to the target through `AppState` resolution, applies an edit with `apply_reference_edit`, refreshes the chip catalog, calls `retarget` so the picker follows the rewritten address, clears the editor's tracked reference on close, and returns focus and the cursor to the reference on dismissal or anchor loss. `ReferenceEditOptions::from_snapshot(snapshot, source)` builds the available choices from the semantic snapshot: the entity variants, the selected variant's media, and only selectors that resolve for the target. `ReferenceEditCursor` tracks the active field and highlighted choice for keyboard navigation: Tab and Shift+Tab move between fields, arrows move within a field, Enter applies, and Escape closes. `ReferenceDetailsPanel::new(id, &ReferenceDetailsContent)` is the pure surface, shared with the component gallery; `.editing(options, cursor).on_edit(…)` adds the choice fields. It shows the localized category, the resolved name path, the raw address, the diagnostic for a broken reference and the localized "jump to definition" action with its keyboard shortcut. Tokens: `surface.raised`, `radius.md`, popover elevation, `border.default`, `space.*`, `Kbd`, `InlineAlert`.

#### Field, FieldRow, FormSection, SettingRow

| Component | API | Rule |
| --- | --- | --- |
| `Field` | `Field::new(label).description(…).error(Option<SharedString>).required().child(control)` | Top label `FieldLabel`, gap 6; description and error below at 4; error text `status.danger` |
| `FieldRow` | `FieldRow::new().child(Field…)` | Paired short fields split evenly side by side, gap 12 |
| `FormSection` | `FormSection::new(id).title(…).description(…).collapsible(bool).child(…)` | 20 between groups; when collapsible it is an "Advanced" group using the expand/collapse pattern |
| `SettingRow` | `SettingRow::new(title).description(…).control(…)` | Label + description on the left, control on the right; `border.hairline()` between rows; control moves below at narrow widths |
| `FormActions` | `FormActions::new().secondary(…).primary(…).leading(…)` | Right-aligned at the bottom of the card, with `leading` holding a dangerous action |
| `FormActionsBand` | `FormActionsBand::new(actions)` | Bottom page footer at `layout.form_actions_height` 56: `surface.canvas`, `border.subtle` top hairline, pinned to the bottom of the page |

Use `Field::id(id)` to reveal an error line in a single form container. The error fades in with `motion.fast` while its line expands with `motion.emphasis`. Increment `rejection_generation` on each rejected submission to shake the input slot while the label and error stay in place. Reduced motion keeps the error fade and expands the height immediately. Omit the motion ID for fields in virtualized rows.

Tokens: `TypographyRole::FieldLabel`, `Caption`, `Body`; `style.space.field_label_gap` 6, `field_detail_gap` 4, `field_gap` 12, `section_gap`; `border.hairline()`. Replaces the legacy settings field, form-action, detail-row, and settings-row helpers and the 84 px left label column; read-only value rows use `Field` with `Body` or `Code` text, and forms use the shared `InputField`, `TextareaField`, `SelectField`, `SelectTrigger`, `NumberField`, `CheckboxField`, `SwitchField`, and `FilterChip` controls with error states driven by `Field::error`.

#### ChoiceCard and ColorSwatch

| Component | Purpose | API | Tokens |
| --- | --- | --- | --- |
| `ChoiceCard` | Visual options: style (Precision / Tactile), palette (Graphite / Paper / Tide), appearance | `ChoiceCard::new(id, label).preview(impl IntoElement).selected(bool).on_click(…)` | `Surface` Interactive; selected 2 px `accent.default` stroke, unselected 1 px `border_hairline()`, padding compensates by `(border_width − border.width)` so content does not shift, check at the top right |
| `ThemePreview` | Miniature interface inside a ChoiceCard: sidebar bar, card, primary button swatch, drawn with the target theme's tokens | `ThemePreview::new(&AppTheme)`, 120 × 80 | Target theme's `surface.*`, `accent.default`, `radius.*` |
| `ColorSwatch` | Accent color selection and color field previews/presets | `ColorSwatch::new(id, color: Hsla, label).selected(bool).with_size(Size).preview_only(bool).on_click(…)` | Hit target square `button_height` (32 Medium / 28 Small); 20 px color fill; selected outer ring 2 px `text.primary` with 2 px gap (28 px visual); unselected hover ring `border.default`; outset focus ring around the hit target; disabled `disabled_opacity()`; `preview_only` keeps the 20 px fill with no interaction styling. Hex color fields pair a `preview_only` swatch with `InputField` and use interactive swatches for preset choices. |

Replaces: the text segmented control and accent color text buttons in `settings/shell_and_general.rs:642` `render_appearance`.

`OptionCard::new(id, label)` renders a selectable option card for structured questions and single- or multi-select lists, with `.label_content(…)`, `.description(…)`, `.description_content(…)`, `.recommended(label)`, `.media(impl IntoElement)`, `.media_missing(bool)`, `.media_compact(bool)`, `.leading_icon(icon)`, `.multiple(bool)`, `.image_first(bool)`, `.focused(bool)`, `.on_click(…)`, `.on_hover_change(…)`, `Sizable`, `Disableable`, `Selectable` and `ParentElement` for inline children such as the "Other…" input. Radio and checkbox indicators use `size_metrics(size).checkbox`; the label uses `Control` 500, descriptions use `Body` secondary text, and the Recommended badge uses `Caption` and `accent.text` on `accent.subtle`, or on `surface.raised` when the card is selected. Unselected cards use `surface.sunken` with a 1 px `border_hairline()` stroke; selected cards use `accent.subtle` fill with a 2 px `accent.default` stroke and compensating padding so content never shifts; hover swaps to `border.strong()`, pressed uses the pressed state layer, keyboard focus uses an inset focus ring, and disabled uses `disabled_opacity()`. `option_media_size(theme, image_first)` reports the 4:3 thumbnail request size: `layout.candidate_thumbnail_height` tall in the image-first grid or `space.control_height × 2.5` wide in the leading layout; `option_media_size_for(theme, image_first, compact)` returns the 68 px leading size when `media_compact` is enabled, and callers enable it below 420 px of option content width so the label and Recommended badge keep the text column. Leading tiles use that fixed size, image-first tiles span the card width at a 4:3 aspect ratio, and both are rounded with `radius.md`. The missing-media tile uses a dashed `border.default` frame, muted `image-off` icon with an `Image` role and `design.option_card.media_missing` tooltip. The component keeps the default arrow cursor and exposes `Role::RadioButton` or `Role::CheckBox` with `aria_toggled`.

### Collections

#### Row

| Item | Content |
| --- | --- |
| Purpose | All interactive list rows: inside nav items, file tree, search results, recent projects, table rows, menu-style lists |
| API | `Row::new(id).leading(…).child(…).trailing(…).trailing_actions(…).reserve_trailing_actions().depth(usize).selected(bool).disabled(bool).instant_selection().on_click(…)` |
| Tokens | `size_metrics(size).list_row_height` (Medium 32); rest background `theme.transparent()`; hover, pressed, selected, selected+hover and selected+pressed are translucent `state_layer(theme.transparent(), …)` overlays; `accent.text`; inset focus ring; `radius.sm` |
| Rules | Rows paint no opaque `surface.panel` at rest, so they inherit panel, raised or sunken parents. Selection animates the alpha of the translucent selected overlay; hover and active stack on top; the trailing action backdrop uses the matching translucent overlay. Selected list rows show an indicator and `FontWeight::MEDIUM`. `.multiline()` lets the row grow with its content. Trailing actions overlay the trailing edge on hover, focus or selection, so they add no resting width and cover the trailing metadata underneath. `.reserve_trailing_actions()` keeps a flowing placeholder instead, for rows whose trailing columns must not move, such as project list tables. A focused row with `on_click` activates on Enter and Space; disabled rows ignore both. |

| Motion | Persistent click-selected lists use the default `motion.normal` selection mix. Keyboard-highlight lists call `.instant_selection()` so the background, text color and indicator change in the same frame, as [Interaction Guidelines · Interaction States](UX_GUIDELINES.md#interaction-states) requires. |
| Replaces | `design.rs:262` `list_row`, `design.rs:284` `focusable_row`, `settings.rs:233` `table_row`, `workspace/file_tree.rs:819` `file_row`, `workspace/search.rs:345` `result_row`, the two hand-written hover usages in `shell/root.rs` (`:235-236`, `:330-331`), `agent/panel.rs:544-545`, `home/home.rs:834-835`, and all `.blend(state.*)` overlays |

#### NavItem and AppSidebar

| Item | Content |
| --- | --- |
| Purpose | Global sidebar, settings sidebar, workspace file panel top switch |
| API | `AppSidebar::new(id).collapsed(bool).header(…).footer(…).section(NavSection)`; `NavSection::new(id).title(…).item(…).hide_when_collapsed(bool)`; `NavItem::new(id, icon, label).count(usize).status(StatusTone).selected(bool).on_click(…)` |
| Caption | A section title is `Caption` in `text.muted`, aligned to the leading icon at the row’s horizontal padding. No extra gap precedes the first group; each later titled group has `space.section_gap` above it. The caption is hidden on the 52 rail, while `hide_when_collapsed` still controls the section itself. Captions do not restyle or re-indent rows. |
| Implementation | Based on Kit `Sidebar` (`collapsible`, `collapsed`, `gpui-component-0.12.0/src/sidebar/mod.rs:276,282`), width tokens `layout.sidebar_width` / `rail_width` |
| Motion | Navigation selection switches immediately through `Row` with no sliding indicator. Document tabs switch instantly. |
| Replaces | `shell/root.rs:1087` sidebar assembly, `settings/shell_and_general.rs:1770-1802` hand-written settings sidebar |

#### SimpleTable

| Item | Content |
| --- | --- |
| Purpose | Tables with a limited number of rows on settings pages (providers and models, media models, MCP servers) |
| API | `SimpleTable::new(id).column(TableColumn::new(key, title).width(ColumnWidth::{Fixed(Pixels), Flex(f32)}).align(…).mono())`, `.row(TableRow::new(row_id).cell(…).selected(bool).on_click(…).expanded(Option<AnyElement>))`, `.empty(EmptyState)` |
| Tokens | Header `surface.sunken` + `Caption` `text.secondary`; row lines `border.hairline()`; `size_metrics(size).table_row_height`; empty values `—` in `text.muted` |
| Rules | Rows use `Row`; expandable rows put the chevron at the row start, and the expanded area follows the interaction guidelines; over 200 rows switches to Kit `DataTable` |
| Replaces | `settings.rs:204` `table_surface`, `:213` `table_head`, `:225` `table_head_cell`, `:233` `table_row`; column width constants in `settings/models.rs:1339/2094` and `settings/connectors.rs:850` (`settings/models.rs:26-32`). The logs page keeps using Kit `DataTable` (`settings/logs.rs:932`), with row styles unified through the projection |

#### Disclosure

| Item | Content |
| --- | --- |
| Purpose | Expandable rows or cards: log details, Agent tool calls, advanced groups, folders |
| API | `Disclosure::new(id).bordered(bool).expanded(bool).summary(…).child(…).on_change(…)`. Enable `bordered(true)` for a subtle frame and panel padding around the summary and content. |
| Motion | Expand/collapse pattern: chevron `Icon::rotate` + content opacity `motion.normal` + height `motion.emphasis` |

#### DiffView

| Item | Content |
| --- | --- |
| Purpose | Read-only line diffs with line numbers and change tinting, used by the Assistant file-change approval card |
| API | `DiffView::new(id, lines).with_size(…).omitted_lines(usize).binary(bool)`; `DiffLine::new(DiffLineTone::{Context, Added, Removed, Gap}, Option<u32>, text, skipped)` and `DiffLine::gap(skipped)` |
| Tokens | `TypographyRole::Code` for rows, `Caption` for gap and footer copy; `text.primary`, `text.muted`, `status.success`, `status.danger`; `surface_tint(status.success)` and `surface_tint(status.danger)`; `space.field_detail_gap`, `space.control_height`, `radius.xs` |
| Behavior | One soft-wrapping row per line with a right-aligned muted line-number gutter, a `+` / `−` / space prefix, tinted added and removed rows, and no background on context rows. Gap rows show a centered muted `⋯ N unchanged lines` caption (`⋯` when `skipped` is 0). Binary content shows a muted binary caption; omitted lines show a muted footer caption. The component never scrolls; its host owns scrolling. |

#### AppMenuItem

| Item | Content |
| --- | --- |
| Purpose | Every DropdownMenu / ContextMenu item |
| API | `AppMenuItem::new(label).icon(IconName).action(Box<dyn Action>).shortcut_from(FocusHandle).checked(bool).danger().disabled(bool).accessibility_label(…).content(render).on_select(…)`; `AppMenu::new().item(…).separator().submenu(label, submenu).submenu_with_concept(Concept, label, submenu).build_in(menu, window, cx) -> PopupMenu` |
| Rules | `AppMenu` counts at build time whether any item has an icon and decides whether the whole group reserves an icon column; shortcuts use the `Shortcut` role, right-aligned; dangerous items `status.danger` |
| Replaces | `design.rs:78` `menu_item`, `:82` `danger_menu_item`, `:86` `check_menu_item`, `:98` `menu_action_item`, `:116` `menu_row`, `canvas/panel.rs:1705` `canvas_menu_item`, the items in `workspace/file_tree.rs:903` `file_row_menu`, tab menu items in `workspace/tabs.rs` |

### Feedback

#### EmptyState

| Item | Content |
| --- | --- |
| Purpose | Empty for the first time, empty within a region, no results |
| API | `EmptyState::new(id, icon, title).variant(EmptyStateVariant::{Page, Inline, Compact}).description(…).action(…).art(Option<GenerativeArt>).artwork(impl Into<SharedString>).drop_target(Option<DropZone>)` |
| Tokens | Page: with `artwork`, a 240 × 180 (`4:3`) curated-art frame with `border.subtle` and `Elevation::Node` shadow replaces the icon circle; with `art` only, a 160 × 120 generated graphic; otherwise icon 32 in a 64 px `accent.subtle` circle; `SectionTitle` + `Body`, `radius.card`; Inline: icon 16 + `Body`; Compact: one line `Caption`. Height is decided by the parent |
| Rules | `art` and `artwork` are only allowed for page-level empty states at E1 and above ([Icons and Illustrations · Placement](ICONOGRAPHY.md#placement-and-sizes)); in-region states and E0 pages use icons only. `artwork` paints over `art`, which remains the loading fallback |
| Replaces | `home/projects.rs:578` `render_empty`, `home/plugins.rs:40-75` (including the 402-high container), `home/assets.rs:1465-1500`, `settings/logs.rs:863`, `workspace/workspace.rs:955,967`, the activity column empty text in `home/home.rs:1098/1137`, the empty cards in `settings/connectors.rs:846/936`, the details empty state in `settings/models.rs:2200`, `agent/panel.rs` empty conversation |

#### InlineAlert

| Item | Content |
| --- | --- |
| Purpose | Persistent region-level condition |
| API | `InlineAlert::new(id, message).tone(StatusTone::{Info, Success, Warning, Danger}).title(…).detail(external_message).action(Button).dismissible(bool)` |
| Implementation | Selectable Kit `Label`s for the title, message and detail in a tone-tinted surface with a tone-colored left accent border, a subtle border on the other sides and matching corner radii (`design/inline_alert.rs`). The Danger tone always adds an icon-only copy `IconButton` that copies the title, message and detail; screens do not add their own. |
| Tokens | `border.subtle`, tone-colored icon and left accent, `radius.md`, `Body` |
| Replaces | The custom-drawn error bar in `state/errors.rs`; the "temporarily unavailable" text in `home/plugins.rs` and `settings/shell_and_general.rs:1682` |

#### Toast

Keep the `Toast::{info, success, error}` API of `crates/ui/src/design/toast.rs` (`toast.rs:21-113`). Changes: the card becomes `Surface` Floating + a 3 px tone color bar on the left; `ToastMotion` is constructed from `style.motion` (entrance `motion.normal`, exit `motion.fast`, offset `distance_short`), no longer `ToastMotion::sonner()` (`toast.rs:369`, whose 400 / 200 ms are in `gpui-base-0.12.0/src/toast.rs:46-55`); the `AUTO_DISMISS_TIMEOUT` rule is per tone as specified in the interaction guidelines. `.action(label, run)` can be called more than once to place a short row of actions on one toast, such as `Undo` + `View trash` on the 8 s discard toast; the first action keeps the `toast-action` test id and later actions use `toast-action-N`. Error toasts render the message in a selectable `Label` and add an icon-only copy `IconButton` before the close button, matching `InlineAlert`'s Danger tone; it copies `.copy_text(...)` or the message by default, configures its element ID with `.copy_button_id(...)`, and confirms with `Concept::Copied`.

#### StatusBadge and StatusDot

| Item | Content |
| --- | --- |
| Purpose | Running, saving, connection, log level, model configuration status |
| API | `StatusDot::new(StatusTone)`; `StatusBadge::new(StatusTone, label).variant(StatusBadgeVariant::{Dot, Soft})`; `StatusTone::{Neutral, Info, Success, Warning, Danger, Running}` |
| Tokens | Dot 6 px; `status.*`; the Soft variant background is the tone color at 12%; `Tag` role; Running is `accent.default` and pulses opacity with `motion.slow` × 4 cycles when `allows_ambient`, stopping when the window is idle |
| Replaces | Status dots in `home/home.rs:1067`, `shell/root.rs:241`, `settings/connectors.rs:948`, `workspace/workspace.rs:806,1322`; `canvas/node_card.rs:470/479` `status_dot`/`status_dot_with`; `home/projects.rs:900` `subtle_tag`; `workspace/workspace.rs:633` save badge; `settings/logs.rs:439` `level_color` |

#### TextStateSwap

Use for short state labels such as the workspace save indicator and the RunBar phase. Call `TextStateSwap::new(id, label).reserve(labels)` with a stable ID and all localized states to reserve the width of the widest label. The outgoing label fades out while the incoming label fades in from half of `motion.distance_short` over `motion.fast`. Reduced motion keeps the fade in place.

#### RollingNumber

| Item | Content |
| --- | --- |
| Purpose | Canvas zoom, task and RunBar progress, and quoted costs or counts |
| API | `RollingNumber::new(id, formatted_text).value(numeric_value).mode(RollingMode::{Odometer, PopIn}).size(size).text_color(color).reserve(widest_text)` |
| Formatting | Pass formatted display text and the numeric value when available for direction. Each digit uses the monospace Metadata role. Slots align from the right and non-digit characters appear directly. |
| Motion | Odometer rolls changed digits in the direction of the change over `motion.normal` on `easing_move`. PopIn uses a short vertical fade over `motion.fast`. New targets start from the sampled visual state. Reduced motion keeps only a fade capped at `motion.fast`, and an unfocused window settles on the target without scheduling frames. |
| Width | Reserve a representative maximum for bounded values such as a percentage. The visible number stays aligned to the right edge of the slot. |

#### CountBadge

| Item | Content |
| --- | --- |
| Purpose | Quantities needing attention: to review, failed, running task count |
| API | `CountBadge::new(count: usize).attention(bool)`; optional `.id(stable_id)` enables `RollingMode::PopIn` and sizes to the current label |
| Tokens | Height 16, min width 16, horizontal padding 4; `Metadata` 10/14; neutral background `state.pressed`, `accent.default` background when `attention`; > 99 shows "99+" |
| Rules | [Common Patterns · Badges](PATTERNS.md#badges-counts-and-status-dots); never appears on the same object as StatusDot |

#### TaskCenter

| Item | Content |
| --- | --- |
| Purpose | Background task entry and task list; no notification center ([Decided #18](DESIGN_LANGUAGE.md#decided)) |
| API | `TaskCenterButton::new(id)` (status bar and sidebar bottom), with `icon_only(true)` for the collapsed sidebar rail; `TaskCenterPopover` (width 360) reads the task list from `AppState` |
| Rows | Bound the scroll area below the fixed header and apply `floating_shadow(Elevation::Popover)` to the panel. Show progress and task-specific actions in active and recent rows without visible group headings. |
| Rules | [Common Patterns · Long Tasks and Queues](PATTERNS.md#long-tasks-and-queues) |
| Replaces | The "N 个任务运行中" (N tasks running) text in `workspace/workspace.rs:1328` |

#### DropZone

| Item | Content |
| --- | --- |
| Purpose | Target highlight for external file and in-app drag and drop |
| API | `DropZone::new(id).accepts(Vec<AssetType>).label(…).on_drop_paths(…).on_drop_assets(…).frameless().child(…)` (**NEW** `.frameless()`; on a frameless zone, `Styled` sets the single frame's size, fill, border, radius and shadow) |
| Implementation | `drag_over::<ExternalPaths>` + `on_drop`; the default zone draws the outer frame with `border_dashed` (`gpui-pre-0.3.15/src/styled.rs:500`). `frameless()` suppresses the zone frame and background, leaving the caller's `Styled` frame on the zone itself; drag over applies an `accent.default` border and `accent.subtle` fill on top of it |
| Tokens | Default: 2 px `accent.default` dashed border, `accent.subtle` background, centered `Caption`. Frameless: the caller provides the single border and fill; drag over overrides them with an `accent.default` border and `accent.subtle` fill |
| Rules | [Media Presentation · Drag and Drop](MEDIA.md#drag-and-drop), [Common Patterns · Drag and Drop](PATTERNS.md#drag-and-drop). The Home composer uses a frameless zone so it draws one border and keeps its focus shadow; the default rendering is unchanged |

#### StageProgress

| Item | Content |
| --- | --- |
| Purpose | Multi-stage task progress |
| API | `StageProgress::new(id).stages(Vec<SharedString>).current(usize, Option<f32>).failed(Option<usize>)` |
| Logic and tests | Unit-test the pure function that computes each segment's fill ratio from `(current, progress, failed)` |
| Tokens | Segment height 4, gap 2, `radius.xs`; `accent.default`, `state.pressed`, `status.danger`; `spring_move` |

### Overlays

#### AppDialog and DialogActions

| Item | Content |
| --- | --- |
| Purpose | All Dialogs and AlertDialogs |
| API | `AppDialog::new(id).variant(DialogVariant::{Form, Confirm, Destructive}).size(DialogSize::{Small, Medium, Large, Preview}).title(…).subtitle(…).hint(…).max_h(px).body_scroll(ScrollHandle).child(…).actions(DialogActions::new().cancel(…).primary(…).leading(…)).dirty(bool)`; `window.open_app_dialog(move \|window, cx\| AppDialog::new(…))`. `Preview` takes the widest overlay width for media, below `layout.browse_max_width` and inside `layout.overlay_edge_margin`. |
| Implementation | A form uses `DialogTokens`: root horizontal padding `header_padding_x` 16, top `header_padding_y` 12, bottom 0; `border.default` stroke; the body is full-bleed (`mx(-header_padding_x)`, `px`/`py dialog.body_padding` 16, `space.section_gap` between children); the footer band is full-bleed (`mx(-header_padding_x)`, `px dialog.footer_padding_x` 16, `py dialog.footer_padding_y` 12, `dialog.action_gap` 8, `surface.sunken`, top `border.width` `border.subtle`, bottom `radius.overlay − border.width`); cancel/primary gap is `dialog.action_gap`. Alert variants use uniform `dialog.alert_padding` 20, block gap `dialog.alert_gap` 14 and a plain right-aligned footer without the band. `hint` adds supporting text; `max_h` caps the dialog and constrains its scrolling body; `dialog_chrome_size`/`dialog_body_max_height_within` compute the chrome from header/footer/body tokens and border widths. |
| Tokens | `surface.raised`, `radius.overlay`, `shadow(Elevation::Overlay)` + `floating_shadow`, `surface.scrim`, `ModalTitle`, `Body`, `DialogTokens`, `layout.dialog_*`; the 32 px icon container of Destructive is `danger_surface()` |
| Replaces | `design.rs:359` `dialog_style`, `:365` `dialog_close_button`, `:376` `closable_dialog`, `:387` `alert_dialog_style`, `:393` `dialog_width`, `:399` `dialog_footer`, `:414` `confirm_footer`, `settings.rs:317` `styled_dialog`, `:321` `styled_alert`, `:330` `modal_title`; preferred-width literals 360 / 392 / 420 / 440 / 456 in various places |

### Media

All components live in **NEW** `crates/ui/src/design/media/`. Rules are in [Media Presentation](MEDIA.md).

#### MediaFrame

| Item | Content |
| --- | --- |
| Purpose | Every media frame: ratio, fit, neutral background, transparent checkerboard, loading / error states, badges |
| API | `MediaFrame::new(id, source: MediaSource).fit(MediaFit::{Cover, Contain}).aspect(Option<f32>).focal(Option<Point<f32>>).badge(…).state(MediaState).corner_radius(Pixels).fill_container()`; `MediaState::{Loading, Ready, Broken, Missing, Unsupported(ext), TooLarge, NoPermission}` |
| Rendering | The image, scrims, badges, and state overlays clip to the frame's actual measured bounds and resolved corner radius; a scrim never extends past the image or paints square corners |
| Tokens | `media_backdrop()`, `media_checker()`, `radius.sm`; loading fade-in `motion.fast` |
| Logic and tests | Unit-test the decode size steps, Cover / Contain target pixel calculation, and EXIF orientation as pure functions |
| Replaces | `canvas/node_card.rs:433` `thumbnail`, the image area in `home/assets.rs:1160-1176`, the cover image in `home/projects.rs:800-820` |

#### TrashCard

| Item | Content |
| --- | --- |
| Purpose | Trash panel thumbnail card: image, video poster, audio waveform/icon tile, concept icon tile with extension, or skeleton placeholder |
| API | `TrashCard::new(id, thumbnail: TrashCardThumbnail, title, caption)`, `.caption_warning(bool)`, `.focused(bool)`, `.busy(bool)`, `.preview_enabled(bool)`, `.restore_label(…)`, `.more_label(…)`, `.preview_label(…)`, `.delete_label(…)`, `.disabled_reason(…)`, `.selected(bool)`, `.on_click(…)`, `.on_restore(…)`, `.on_preview(…)`, `.on_delete(…)`; `TrashCardThumbnail::{image(source), video(source), audio(), file(asset_type, extension), skeleton()}` with `.presentation(Option<ThumbnailPresentation>)`, `.duration(Option<Duration>)`, `.peaks(Option<Arc<[f32]>>)`, `.poster_failed(bool)` |
| Rendering | `Surface`-style `surface.raised` card with `radius.card`; the thumbnail is a 4:3 `MediaFrame` Cover for images and video (`MediaBadge::Duration` on video), a neutral `surface.sunken` audio tile with `Waveform` when peaks exist or the `Audio` concept icon otherwise, and a `surface.sunken` concept icon tile with an extension badge for documents/other files. Skeleton cards show Kit `Skeleton` thumbnail and text bars. |
| Tokens | `surface.raised/sunken`, `border.default`, `accent.default`, `state.*` layers, `status.warning` for the caption warning, `focus_ring(Outset, surface.panel)` when focused, `radius.card/sm/xs/full`, `space.*`, `IconButton`, `action_button_sized`, `AppMenu`, `AppMenuItem`, `Waveform`, `MediaFrame` |
| States | Selected draws a 2 px `accent.default` outer ring with the surface gap outside the thumbnail plus an 18 px check badge in the top-left; focused shows the focus ring and reveals the overlay; hovering or focusing reveals a `Restore` primary small button and a `More actions` outline icon button opening `Preview` (disabled when not previewable) and `Delete permanently` (danger) in the `AppMenu`. The overlay stops propagation so card selection is unaffected; disabled actions use `disabled_reason` in the tooltip. The cursor is the arrow. |
| Rules | Building block for `workspace/trash`; the screen owns selection, clicks, filtering, menus' command behavior and the virtualized grid. |
| Replaces | The text `Row` trash entries in `workspace/project_trash.rs` (`trash_entry_row`). |

#### MediaCard and MediaGrid

| Item | Content |
| --- | --- |
| Purpose | Asset grid, picker, generation gallery |
| API | `MediaCard::new(id, entry).density(Density).selected(bool).selection_mode(bool).on_open(…)`; `MediaGrid::new(id, state).view(MediaView::{Grid, Rows, List}).density(Density::{Compact, Standard, Comfortable}).items(…)` |
| Implementation | Grid and List use `uniform_list`; Rows (equal-height rows) use `list` + `ListState` (`gpui-pre-0.3.15/src/elements/list.rs:24`, `:313`); selection and focus are saved by ID |
| Logic and tests | Unit-test the column count and the equal-height row distribution algorithm as pure functions |
| Replaces | Grid rows and cells in `home/assets.rs:1052-1188` |

#### MediaViewer and CompareView

| Item | Content |
| --- | --- |
| Purpose | The only media preview: dialog or full screen, and before/after comparison |
| API | `MediaViewer::open(app, items: Vec<MediaItem>, index, origin: Option<ViewerOrigin>, window, cx)` and `CompareView::new(id, before, after).mode(CompareMode::{SideBySide, Slider})` |
| Behavior | A session opens in the presentation chosen by `UiPreferences::media_preview_mode()` and switches between dialog and full screen in place. In full screen the viewer uses a measured thumbnail rectangle and its cached raster to animate into the Contain target frame with `motion.slow` and `easing_move`. Closing resolves the current source rectangle. A clipped, missing, or different source uses a `motion.fast` fade, as does reduced motion. Esc returns focus to the source or its collection. The compare slider follows the pointer directly; `CompareState::reset()`, double-clicking the divider, and `Home` / `Space` / `End` (0% / 50% / 100%) settle with `MotionSpring::Control`, and Reduced Motion places the divider immediately. Zoom, pan, and keyboard behavior are in [Media Presentation · Preview and Viewer](MEDIA.md#preview-and-viewer). |
| Modal checks | Dialogs opened from background work call `MediaViewer::modal_active(window, cx)` instead of `window.has_active_dialog(cx)`, because the viewer is not an `AppDialog` |
| Logic and tests | Unit-test the zoom and pan constraints, stopping at the ends, and the slider clip width as pure functions |
| Replaces | `ImageViewer`, `open_image_viewer`, and `open_video_viewer` in `home/asset_viewer.rs` |

#### GenerationFrame

| Item | Content |
| --- | --- |
| Purpose | Placeholder and seven states for AI generation results |
| API | `GenerationFrame::new(id, aspect).status(GenerationStatus).elapsed(Duration).progress(Option<f32>).compact(bool).on_cancel(…).on_retry(…)`; `GenerationStatus` maps one-to-one to `crates/app/src/media_generation.rs:40-48` |
| Tokens | Kit `Shimmer`; `accent_gradient()` progress fill; `status.danger_surface`; generation reveal and glow-tier celebration |
| Behavior | A visible Running frame keeps a static copy of its loading layer while that layer fades out. The result fades in as its height clip opens downward, with one pulse of the accent border. A result displayed after mounting starts fully revealed. Reduced Motion uses a fast cross-fade with the clip open and the glow omitted. Compact frames omit the caption and action footer. |
| Location | Semantic canvas node cards (`crates/ui/src/canvas/nodes/semantic.rs`): image, video, and audio generation cards show the compact Running frame while queued or generating (`16:9` for image and video, `16:5` for audio). An adopted image result renders in the same frame with `Contain` framing and a card aspect clamped between portrait `3:4` and landscape `16:9`; adopted video results use a `Contain` poster frame with play and duration badges. Generation cards in non-active states show their status in the metadata row at Full and Compact or as a state dot with tooltip on the icon or preview at Minimal and Glyph. |

#### VideoPlayer, Waveform, AudioPlayer, MiniPlayer

| Item | Content |
| --- | --- |
| Purpose | Video and audio display, control, and cross-page playback ([Decided #13, #14, #19](DESIGN_LANGUAGE.md#decided)) |
| API | `VideoPlayer::new(id, source).autoplay_muted(bool).loop_(bool).play_on_ready().markers(Vec<Duration>)`, `VideoPlayer::seek(position: Duration, cx)`; `Waveform::new(id, peaks: Arc<[f32]>).progress(f32).on_seek(…)`; `AudioPlayer::new(id, source)`; `MiniPlayer` (reads the global `PlaybackState`) |
| Markers and seek | `markers(Vec<Duration>)` draws 2 px clip-boundary ticks on the scrub bar aligned to the thumb travel, using `border_strong()` so they stay visible in Light and Dark; ticks are hidden when the media duration is unknown and never take pointer input. `seek(Duration, cx)` clamps to the media duration and uses the accurate seek path. |
| Implementation | Depends only on the Openflow playback interface, never calling platform media APIs directly ([Media Presentation · Playback Backends](MEDIA.md#playback-backends)); macOS video frames use `surface()` (`gpui-pre-0.3.15/src/elements/surface.rs:36`), Linux and Windows use per-frame `RenderImage` and release old frames with `window.drop_image` (`window.rs:5697`); the waveform uses `canvas()` + `paint_quad` |
| Motion | The mini player slides in with `motion.normal` and Enter easing and fades out with `motion.fast` and Exit easing. During exit, it retains the last track and time and disables its buttons. The waveform playhead interpolates forward playback reports with `motion.fast` and Linear easing. Pause and seek place it immediately. Reduced Motion keeps a fast mini-player fade and places the playhead immediately. |
| Location | `crates/ui/src/design/media/{video,waveform,audio}.rs`; ownership of `PlaybackState` is decided by the playback interface design task |

#### AttachmentChip and MediaInfo

| Item | Content |
| --- | --- |
| Purpose | Attachments in inputs and messages; metadata in the details column and info column |
| API | `AttachmentChip::new(id, attachment).on_remove(…)` (56 × 56 thumbnail for images, icon + name for other types); `MediaInfo::new(entry).provenance(Option<Provenance>)` |
| Implementation | MediaInfo is based on Kit `DescriptionList` |
| Replaces | The attachment chips in `home/home.rs:718-760` and the ad hoc detail rows in `home/assets.rs:1236` |

### Expressiveness

#### GenerativeArt

| Item | Content |
| --- | --- |
| Purpose | Project cover fallback, page-level empty states, Welcome hero fallback, generation queue placeholder, full-page errors |
| API | `GenerativeArt::new(seed: u64).tone(ArtTone::{Vivid, Soft, Muted})` + `Styled` (size only) |
| Rendering | Inside `canvas()` (`gpui-pre-0.3.15/src/elements/canvas.rs:10`), uses `PathBuilder` (`path_builder.rs:185`, `:196`) to construct one of four brand motifs (`ArchStage`, `SilkFlow`, `ApertureArc`, `LightPlanes`) from 3–5 primitives, filling curated gradients with `paint_path` (`window.rs:5252`) and adding a 1.5 px hairline stroke; all colors come from `curated_cover_gradient(seed)`, `curated_cover_accent(seed)`, and `text.primary`; static geometry cached per seed and bounds |
| Logic and tests | Seed → composition parameters as pure functions: the same seed is stable, different seeds distribute motifs and curated palettes, and all coordinates are within 0–1 |
| Rules | [Design Language · Generative Art](DESIGN_LANGUAGE.md#generative-art), [Icons and Illustrations · Illustrations](ICONOGRAPHY.md#illustrations) |

#### Celebration

| Item | Content |
| --- | --- |
| Purpose | Glow-tier and particle-tier celebration of creation milestones |
| API | `Celebration::glow(id)` wraps the target element; `Celebration::burst(id, origin)` draws particles once above the target; the global `CelebrationGate` enforces "once per object, at most once in 10 s" |
| Implementation | The glow is an opacity animation of the `accent_glow()` outer shadow; particles are 8 `paint_quad` calls inside `canvas()`, driven once by `with_animation` (`gpui-pre-0.3.15/src/elements/animation.rs:98`); under reduced motion only the glow opacity is kept (`ReducedMotion::Continue`) |
| Logic and tests | Unit-test `CelebrationGate` throttling and deduplication |
| Rules | [Design Language · Celebration](DESIGN_LANGUAGE.md#celebration) |

### Brand

#### CoverArt

| Item | Content |
| --- | --- |
| Purpose | Project card cover: shows the image when a cover exists; otherwise shows one of four curated light/dark JPEG covers over a `GenerativeArt` loading fallback |
| API | `CoverArt::new(project_id: &str, name: SharedString).image(Option<ImageSource>).status(Option<StatusBadge>)` |
| Rendering | `CoverArt` keeps a `4:3` frame; the curated asset is selected by `cover_art_path(seed, mode)` and cropped with `ObjectFit::Cover`; `GenerativeArt::new(cover_fallback_seed(seed)).tone(Soft)` (aligned to the curated cover's color family to prevent load-time color flash) stays underneath as the decode fallback; a bottom `cover_scrim()` protects the first-character monogram (`text.primary`, 88%) and a top `cover_top_scrim()` protects the status badge. The cover image and both scrims clip to the actual frame bounds and resolved corner radius. The same project has the same seed in the project card, home "Continue creating", and recent opened |
| Logic and tests | Unit-test the seed-to-cover-slot mapping and curated art asset registration: the same ID is stable, light and dark variants exist for every slot, and the 18 curated assets stay within 1 MiB |
| Replaces | The cover area in `home/projects.rs:800-820` (`:817` folder icon placeholder) |

#### BrandBackdrop

| Item | Content |
| --- | --- |
| Purpose | At most one branded atmosphere per screen: About brand card, AI assistant empty state |
| API | `BrandBackdrop::new().child(…)` |
| Rendering | `hero_atmosphere()` three-layer linear gradient plus an Arch & Rising Flow `canvas()` watermark, built once in prepaint and painted with `PathBuilder::stroke`; the arch scales to the available width and height, so it reads in both the tall AI sidebar and the short About card; static, not following the pointer |

### Foundation Modules

#### `crate::format`

| Item | Content |
| --- | --- |
| Purpose | All data formatting: numbers, percentages, file sizes, dimensions, media durations, task elapsed time, relative time, dates, cost, token counts |
| API | `format::size(bytes)`, `format::dimensions(w, h)`, `format::media_duration(d)`, `format::elapsed(d)`, `format::relative_time(then, now)`, `format::date(ts, now)`, `format::cost(amount, currency, estimate)`, `format::tokens(n)` |
| Logic and tests | Pure functions; unit-test boundary values in both Chinese and English (0, 1, 999, 1000, 59 s, 60 s, 23 h, 7 d, across a year boundary) |
| Rules | [Copy and Formatting · Data Formats](WRITING.md#data-formats) |
| Replaces | `home/assets.rs:182` `format_size`, `:199` `format_modified`, `home/projects.rs:939` `relative_time` |

#### ConceptIcon

| Item | Content |
| --- | --- |
| Purpose | The single mapping from concepts to icons |
| API | `crate::design::icons::concept(Concept) -> IconName`; `asset_type(AssetType) -> (IconName, Option<Category>)`; `node_kind(NodeKind) -> (IconName, Category)`; `status(StatusTone) -> IconName` |
| Rules | [Icons and Illustrations · Concepts and Icons](ICONOGRAPHY.md#concepts-and-icons) |
| Replaces | `home/assets.rs:165` `asset_type_icon`, `canvas/nodes.rs:25` `NodeKind::icon`, `shell/root.rs:82` `SettingsSection::icon` |

#### `crate::layout`

| Item | Content |
| --- | --- |
| Purpose | Window width and height classes |
| API | `WindowClass::from_width(Pixels) -> {Compact, Regular, Wide, Ultra}`; `HeightClass::from_height(Pixels) -> {Short, Regular}` |
| Rules | [Page Layout · Window Sizes](LAYOUT.md#window-sizes); in-region layout uses `container_query`, not window width estimates |
| Replaces | `shell/root.rs:130` `NARROW_WINDOW_WIDTH`, `home/assets.rs:39` and `home/projects.rs:30` `PAGE_SIDE_INSET` |

## New Theme Tokens

All new tokens live in `library/theme/src/` and do not change the palette file format (`library/theme/src/registry.rs:192-195` requires exactly 30 color tokens). New color-like values are `AppTheme` methods derived from existing tokens; new geometry, layout, and motion values are `StyleTokens` fields, one static set each for Precision and Tactile.

| Location | New | Values |
| --- | --- | --- |
| `style.rs` `StyleTokens` | `motion: MotionTokens` | [Design Language · Motion Tokens](DESIGN_LANGUAGE.md#motion-tokens) |
| `style.rs` | `MotionTokens { instant, fast, normal, emphasis, slow, hold, confirm_hold: Duration; stagger_step: Duration; stagger_max_items: usize; distance_short, distance_medium: Pixels; easing_enter, easing_exit, easing_move: CubicBezier; spring_control, spring_move: SpringTokens }` | `CubicBezier { x1, y1, x2, y2: f32 }` and `SpringTokens { response: Duration, damping: f32 }` are ordinary structs constructible in `static` |
| `style.rs` `StyleTokens` | `layout: LayoutTokens` | [Design Language · Spacing Rhythm](DESIGN_LANGUAGE.md#spacing-rhythm) |
| `style.rs` `StyleTokens` | `dialog: DialogTokens` | [Design Spec · Layout Tokens](DESIGN_SPEC.md#layout-tokens) |
| `style.rs` `SpaceTokens` | `field_label_gap`, `field_detail_gap`, `field_gap`, `row_padding_y` | 6, 4, 12, 10 in both styles ([Design Spec · Geometry](DESIGN_SPEC.md#geometry-spacing-and-shadow-mapping)) |
| `style.rs` `RadiusTokens` | `overlay`, `card` | Precision 10 / 8, Tactile 16 / 14 |
| `style.rs` `ElevationTokens` | `overlay_blur`, `overlay_y`, `overlay_spread` | Precision 32 / 12 / −8, Tactile 56 / 24 / −12 |
| `style.rs` `TypographyRole` | `Display`, `Body`, `Hero` | 32/40 600; 13/21 400; 40/48 600 |
| `style.rs` `LayoutTokens` additions | `page_padding_x_compact`, `page_padding_top_compact`, `browse_max_width`, `grid_columns`, `grid_gutter`, `grid_gutter_compact`, `canvas_edge_margin`; workspace shell, panel header, floating toolbar, form actions, settings, candidate strip, and projects table tokens | 32, 24, 1440, 12, 24, 16, 12 / 16 ([Page Layout](LAYOUT.md)); shell, form, settings, and canvas values in [Design Spec · Layout Tokens](DESIGN_SPEC.md#layout-tokens) |
| `app_theme.rs` | `accent_gradient() -> Background` | [Design Language · Expressiveness Tools](DESIGN_LANGUAGE.md#expressiveness-tools) |
| `app_theme.rs` | `media_backdrop(MediaBackdrop) -> Background`, `enum MediaBackdrop { Dark, Light, Gray, Checker }`; `media_checker(size: f32) -> Background` | Fixed neutral values, independent of palette ([Media Presentation · Background](MEDIA.md#background-transparency-and-color)); the checkerboard uses `checkerboard` (`gpui-pre-0.3.15/src/color.rs:841`) |

| `app_theme.rs` `Elevation` | `Overlay` | Reads `overlay_*` |
| `app_theme.rs` `AppTheme` | `border_control()`, `border_strong()`, `border_hairline()`, `accent_glow()`, `scrim_soft()`, `danger_surface()`, `home_background() -> Hsla` | [Design Language · Derived Colors](DESIGN_LANGUAGE.md#derived-colors) |
| `app_theme.rs` | `category(Category) -> Hsla`, `enum Category { Text, Language, Image, Video, Audio, Tool }` | Same as above |
| `app_theme.rs` | `state_layer(base: Hsla, state: Interaction) -> Hsla`, `enum Interaction { Rest, Hover, Pressed, Selected, SelectedHover }` | Composites `state.*` onto the base with `composite_over` (`color.rs:4`) |
| `app_theme.rs` | `focus_ring(placement: FocusRingPlacement, gap: Hsla) -> Vec<BoxShadow>`, `enum FocusRingPlacement { Outset, Inset }` | Outset: first a 2 px `gap` color ring, then a 2 px `border.focus` ring; Inset: a single 2 px inner shadow |
| `app_theme.rs` | `floating_shadow(Elevation) -> Vec<BoxShadow>` | `shadow(elevation)`, with a 1 px `effect.highlight` inner highlight appended in Dark mode regardless of style |
| `app_theme.rs` | `cover_gradient(seed: u64) -> Background`, `hero_wash() -> [Background; 2]`, `curated_cover_gradient(seed: u64) -> Background`, `curated_cover_accent(seed: u64) -> Hsla`, `hero_atmosphere() -> [Background; 3]`, `cover_scrim() -> Background`, `cover_top_scrim() -> Background`, `composer_focus_shadow(surface: Hsla) -> Vec<BoxShadow>` | [Design Language · Gradients](DESIGN_LANGUAGE.md#gradients); the curated methods select a fixed light/dark palette used by `GenerativeArt` and curated cover art |

The new fields and methods on `StyleTokens` and `AppTheme` follow the public type rules in `crates/AGENTS.md`; `MotionTokens`, `LayoutTokens`, and `DialogTokens` are marked `#[non_exhaustive]`.

### Projection to gpui-kit

`apply_to_kit` (`library/theme/src/kit.rs:63`) already projects colors, radii, fonts, `shadow`, and `focus_ring`, but does not write `kit.motion`, so Kit components always use `MotionTokens::default()` (`gpui-component-0.12.0/src/theme/motion.rs:23-44`, `theme/mod.rs:825`). New:

| Kit field | Source |
| --- | --- |
| `kit.motion.duration_instant` | `motion.instant` |
| `kit.motion.duration_fast` | `motion.fast` |
| `kit.motion.duration_normal` | `motion.normal` (the Kit Dialog entrance reads it, `dialog.rs:613`) |
| `kit.motion.duration_slow` | `motion.emphasis` |
| `kit.motion.easing_enter` / `easing_exit` / `easing_move` | `Easing::cubic_bezier(…)` constructed from the corresponding `CubicBezier`; on construction failure keep the Kit default and log one `warn` |
| `kit.motion.spring_control` / `spring_move` | `Spring::new(response).with_damping(damping)` |
| `kit.motion.distance_short` / `distance_medium` | `distance_* / 16` rems |

`MotionTokens` is `#[non_exhaustive]` (`gpui-component-0.12.0/src/theme/motion.rs:7-8`), so the projection can only assign field by field and cannot construct a struct literal. Kit's Switch and Checkbox read `motion_tokens().spring_*` (`switch.rs:235`, `checkbox.rs:226`); Dialog, Resizable, GridLayout, and InputGroup read durations and curves; after projection they follow the style. Kit `Sidebar`'s 200 ms collapse transition is a constant (`sidebar/mod.rs:30`) and is unaffected by the projection.

The remaining color projections stay as they are (`kit.rs:63-208` already covers list, table, sidebar, tab, switch, skeleton, ring, selection, and more); derived colors do not need to enter Kit.
