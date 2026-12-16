# Interface Review Checklist

Every diff that changes interface code (`crates/ui/**`, `library/theme/**`, the drawing parts of `library/node-graph`) is checked item by item during review. Each item is followed by the rule it checks; when there is disagreement, the linked location wins. The review after every code change required by the root `AGENTS.md` must use this checklist for interface changes, and the review conclusion states which items do not apply and why.

Items marked **[machine-checked]** are checked by `crates/ui/tests/integration/style_hygiene.rs` or `crates/ui/clippy.toml` (landed in phase three); passing the machine check does not mean the item passes, and review still has to judge whether new entries in the exception list are reasonable.

## Tokens and Theme

1. **[machine-checked]** No hard-coded colors, durations, corner radii, shadows, or font sizes; every value comes from a theme token or `crate::motion`. Medium is the default control size, inputs use the resting 1 px `border_control()` stroke with `border_strong()` hover and an inset focus ring, and inputs, textareas, selects, number fields, and SelectTrigger follow the shared field frame. → [Component Interfaces · Interface Conventions](COMPONENTS.md#interface-conventions), [Design Language · Motion Tokens](DESIGN_LANGUAGE.md#motion-tokens), [Design Spec · Inputs, Selection, and Folders](DESIGN_SPEC.md#inputs-selection-and-folders)
2. **[machine-checked]** App code and shared components read only `AppTheme`, not `cx.theme()`. → [Design Language · Decided](DESIGN_LANGUAGE.md#decided) #11
3. Switching style (Precision / Tactile), palette, and appearance needs no code changes; both Light and Dark screenshots have been reviewed. → [Design Language · Color](DESIGN_LANGUAGE.md#color)
4. Accent color, gradients, and category colors stay within their respective budgets. → [Design Language · Roles and Budgets](DESIGN_LANGUAGE.md#roles-and-budgets), [Gradients](DESIGN_LANGUAGE.md#gradients)

## Components and Overlays

5. Existing shared components are used; there is no hand-written control, row, card, empty state, or dialog that duplicates a shared component. New components go into `crates/ui/src/design/` first and are added to the component documentation. Fields use `InputField`, `TextareaField`, `SelectField`, `SelectTrigger`, and `NumberField`; checkboxes and switches use `CheckboxField` and `SwitchField`; buttons use `action_button`, `action_button_sized`, or `IconButton` with size chosen at construction. `IconButtonVariant::Outline` keeps the default Kit surface and selected controls use `state.selected` with `accent.text`. → [Component Interfaces · Shared Components](COMPONENTS.md#shared-components), [Buttons and Controls](COMPONENTS.md#buttons-and-controls), [Form and Selection Controls](COMPONENTS.md#form-and-selection-controls)
6. **[machine-checked]** `.hover(` / `.active(` appear only in `crates/ui/src/design/`. → [Component Interfaces · Surface](COMPONENTS.md#surface)
7. The overlay type is right (Tooltip / Popover / Toast / InlineAlert / Dialog / Sheet), with at most one modal layer; `Esc` closes the topmost layer and returns focus. → [Interaction Guidelines · Feedback and Overlays](UX_GUIDELINES.md#feedback-and-overlays-choose-the-lightest-surface-that-works), [Overlay Layers and Scrims](UX_GUIDELINES.md#overlay-layers-and-scrims)
8. **[machine-checked]** Buttons, menu items, rows, and cards use the arrow cursor; only links use the pointing hand. → [Design Language · Cursors](DESIGN_LANGUAGE.md#cursors), [Decided](DESIGN_LANGUAGE.md#decided) #1
9. At most one Primary button per screen; no more than 2 secondary actions in the header. → [Page Layout · Header Structure](LAYOUT.md#header-structure)

## States and Actions

10. Every view has loading, empty, error, and disabled states; disabled controls state the reason. → [Interaction Guidelines · Empty, Loading, Error, and Success](UX_GUIDELINES.md#empty-loading-error-and-success), [Interaction States](UX_GUIDELINES.md#interaction-states)
11. Undoable deletions use hold to confirm + an undo Toast; non-undoable deletions use AlertDialog; the label states the object and the count; the cancel path does not call `app`. → [Decided](DESIGN_LANGUAGE.md#decided) #8, [Common Patterns · Undo and Redo](PATTERNS.md#undo-and-redo)
12. Operations longer than 2 s have progress or a stage name and a cancel; background tasks enter the status bar "任务" (Tasks) entry. → [Common Patterns · Long Tasks and Queues](PATTERNS.md#long-tasks-and-queues)
13. Errors go through the channel for their category, and the copy states the cause and the next step. → [Common Patterns · Error Categories](PATTERNS.md#error-categories), [Copy and Formatting · Error Messages](WRITING.md#error-messages)

## Layout

14. The page applies its archetype, and the content width and grid are correct. → [Page Layout · Page Archetypes](LAYOUT.md#page-archetypes), [Content Width and Grid](LAYOUT.md#content-width-and-grid)
15. At 960 × 700 nothing overflows and the primary action is not truncated; the Short height rules take effect. → [Page Layout · Minimum Size](LAYOUT.md#minimum-size)
16. There is only one scroll owner; sticky elements and splits follow the rules. → [Page Layout · Scrolling and Sticky Elements](LAYOUT.md#scrolling-and-sticky-elements), [Splits](LAYOUT.md#splits)

## Expressiveness

17. The number of expressive elements does not exceed the cap for the screen's E tier; E0 screens (settings, Dialog, menus, tables) have no gradients, generated graphics, or `Display` / `Hero`. → [Design Language · Expressiveness Tiers](DESIGN_LANGUAGE.md#expressiveness-tiers)
18. The page has not turned into "yet another title + card grid"; pages that need a distinctive header have one. → [Design Language · Preventing Sameness](DESIGN_LANGUAGE.md#preventing-sameness)
19. Celebration is used only for the listed milestones, through `CelebrationGate`; the particle tier is used only for the first project and the first generation. → [Design Language · Celebration](DESIGN_LANGUAGE.md#celebration)

## Motion

20. **[machine-checked]** Durations and easing come from `crate::motion`; with reduced motion, spatial movement becomes immediate or cross-fades. → [Design Language · Reduced Motion](DESIGN_LANGUAGE.md#reduced-motion)
21. No animation frames are requested when idle, unfocused, or paused; there are no unconditional timers. → [Design Language · GPUI Feasibility Boundaries](DESIGN_LANGUAGE.md#gpui-feasibility-boundaries), `crates/ui/AGENTS.md`
22. No width, height, or padding change masquerades as scaling; no multicolor SVG illustrations. → [Design Language · GPUI Feasibility Boundaries](DESIGN_LANGUAGE.md#gpui-feasibility-boundaries)

## Icons, Illustrations, and Media

23. **[machine-checked]** Icons for asset types, node types, settings sections, and status come from `design::icons` and match the concept table. → [Icons and Illustrations · Concepts and Icons](ICONOGRAPHY.md#concepts-and-icons)
24. Illustrations use only `GenerativeArt` or theme-paired curated studio art under `resources/art/` (≤ 1 MiB total budget, with `GenerativeArt` fallback), at most one per screen, and never in forbidden places. → [Icons and Illustrations · Illustrations](ICONOGRAPHY.md#illustrations)
25. Media: Cover for browsing, Contain for judging; decode at display size; selection frames sit outside the image; video and audio go only through the playback interface. → [Media Presentation · Thumbnails and Aspect Ratios](MEDIA.md#thumbnails-and-aspect-ratios), [Sizes](MEDIA.md#sizes), [Selection and Multi-Selection](MEDIA.md#selection-and-multi-selection), [Playback Backends](MEDIA.md#playback-backends)

## Copy and Accessibility

26. All visible text goes through `t!()`, with both `en` and `zh-CN`; terminology follows the glossary; numbers, sizes, and times go through `crate::format`. → [Copy and Formatting · Terminology](WRITING.md#terminology), [Data Formats](WRITING.md#data-formats)
27. Interactive elements are keyboard reachable, focus rings are visible, and icon buttons have accessible names and Tooltips. CheckboxField and SwitchField label rows are one clickable hit area; read-only fields are static text skipped by Tab; pointer-interactive controls use Medium or Small, never XSmall. → [Interaction Guidelines · Keyboard and Accessibility](UX_GUIDELINES.md#keyboard-and-accessibility), [Selection Controls](UX_GUIDELINES.md#selection-controls)

## Verification

28. Affected routes and overlays are re-screenshotted with `ui_snapshot`: Light / Dark, `zh-CN` / `en`, 1280 wide and 960 × 700, compared line by line against the screen goals. → [Screen Goals](SCREENS.md)
29. `cargo test -p ui --test integration -- style_hygiene:: i18n::` passes; new exceptions are written into the test's exception list with the reason.
30. **[machine-checked]** Pointer-interactive controls in screens and components use Medium or Small, never XSmall; XSmall is only for inline Kbd, Tag, count/rolling badges, and icons inside tags. → [Design Spec · Size Set](DESIGN_SPEC.md#size-set), [Interaction Guidelines · Selection Controls](UX_GUIDELINES.md#selection-controls), `style_hygiene::xsmall_control`
