# Interface Review Checklist

Every diff that changes interface code (`crates/ui/**`, `library/theme/**`, the drawing parts of `library/node-graph`) is checked item by item during review. Each item is followed by the rule it checks; when there is disagreement, the linked location wins. The review after every code change required by the root `AGENTS.md` must use this checklist for interface changes, and the review conclusion states which items do not apply and why.

Items marked **[machine-checked]** are checked by `crates/ui/tests/style_hygiene.rs` or `crates/ui/clippy.toml` (landed in phase three); passing the machine check does not mean the item passes, and review still has to judge whether new entries in the exception list are reasonable.

## Tokens and Theme

1. **[machine-checked]** No hard-coded colors, durations, corner radii, shadows, or font sizes; every value comes from a theme token or `crate::motion`. → [Component Interfaces · Interface Conventions](COMPONENTS.md#接口约定), [Design Language · Motion Tokens](DESIGN_LANGUAGE.md#动效令牌)
2. **[machine-checked]** App code and shared components read only `AppTheme`, not `cx.theme()`. → [Design Language · Decided](DESIGN_LANGUAGE.md#已决定) #11
3. Switching style (Precision / Tactile), palette, and appearance needs no code changes; both Light and Dark screenshots have been reviewed. → [Design Language · Color](DESIGN_LANGUAGE.md#颜色)
4. Accent color, gradients, and category colors stay within their respective budgets. → [Design Language · Roles and Budgets](DESIGN_LANGUAGE.md#角色与预算), [Gradients](DESIGN_LANGUAGE.md#渐变)

## Components and Overlays

5. Existing shared components are used; there is no hand-written control, row, card, empty state, or dialog that duplicates a shared component. New components go into `crates/ui/src/design/` first and are added to the component documentation. → [Component Interfaces · Shared Components](COMPONENTS.md#共享组件)
6. **[machine-checked]** `.hover(` / `.active(` appear only in `crates/ui/src/design/`. → [Component Interfaces · Surface](COMPONENTS.md#surface)
7. The overlay type is right (Tooltip / Popover / Toast / InlineAlert / Dialog / Sheet), with at most one modal layer; `Esc` closes the topmost layer and returns focus. → [Interaction Guidelines · Feedback and Overlays](UX_GUIDELINES.md#反馈与浮层选最轻够用的表面), [Overlay Layers and Scrims](UX_GUIDELINES.md#浮层层级与遮罩)
8. **[machine-checked]** Buttons, menu items, rows, and cards use the arrow cursor; only links use the pointing hand. → [Design Language · Cursors](DESIGN_LANGUAGE.md#光标), [Decided](DESIGN_LANGUAGE.md#已决定) #1
9. At most one Primary button per screen; no more than 2 secondary actions in the header. → [Page Layout · Header Structure](LAYOUT.md#页头结构)

## States and Actions

10. Every view has loading, empty, error, and disabled states; disabled controls state the reason. → [Interaction Guidelines · Empty, Loading, Error, and Success](UX_GUIDELINES.md#空加载错误与成功), [Interaction States](UX_GUIDELINES.md#交互状态)
11. Undoable deletions use hold to confirm + an undo Toast; non-undoable deletions use AlertDialog; the label states the object and the count; the cancel path does not call `app`. → [Decided](DESIGN_LANGUAGE.md#已决定) #8, [Common Patterns · Undo and Redo](PATTERNS.md#撤销与重做)
12. Operations longer than 2 s have progress or a stage name and a cancel; background tasks enter the status bar "任务" (Tasks) entry. → [Common Patterns · Long Tasks and Queues](PATTERNS.md#长任务与队列)
13. Errors go through the channel for their category, and the copy states the cause and the next step. → [Common Patterns · Error Categories](PATTERNS.md#错误类别), [Copy and Formatting · Error Messages](WRITING.md#错误信息)

## Layout

14. The page applies its archetype, and the content width and grid are correct. → [Page Layout · Page Archetypes](LAYOUT.md#页面原型), [Content Width and Grid](LAYOUT.md#内容宽度与栅格)
15. At 960 × 700 nothing overflows and the primary action is not truncated; the Short height rules take effect. → [Page Layout · Minimum Size](LAYOUT.md#最小尺寸)
16. There is only one scroll owner; sticky elements and splits follow the rules. → [Page Layout · Scrolling and Sticky Elements](LAYOUT.md#滚动与吸顶), [Splits](LAYOUT.md#分栏)

## Expressiveness

17. The number of expressive elements does not exceed the cap for the screen's E tier; E0 screens (settings, Dialog, menus, tables) have no gradients, generated graphics, or `Display` / `Hero`. → [Design Language · Expressiveness Tiers](DESIGN_LANGUAGE.md#表现力分级)
18. The page has not turned into "yet another title + card grid"; pages that need a distinctive header have one. → [Design Language · Preventing Sameness](DESIGN_LANGUAGE.md#防止千篇一律)
19. Celebration is used only for the listed milestones, through `CelebrationGate`; the particle tier is used only for the first project and the first generation. → [Design Language · Celebration](DESIGN_LANGUAGE.md#庆祝)

## Motion

20. **[machine-checked]** Durations and easing come from `crate::motion`; with reduced motion, spatial movement becomes immediate or cross-fades. → [Design Language · Reduced Motion](DESIGN_LANGUAGE.md#减弱动效)
21. No animation frames are requested when idle, unfocused, or paused; there are no unconditional timers. → [Design Language · GPUI Feasibility Boundaries](DESIGN_LANGUAGE.md#gpui-可行性边界), `crates/ui/AGENTS.md`
22. No width, height, or padding change masquerades as scaling; no multicolor SVG illustrations. → [Design Language · GPUI Feasibility Boundaries](DESIGN_LANGUAGE.md#gpui-可行性边界)

## Icons, Illustrations, and Media

23. **[machine-checked]** Icons for asset types, node types, settings sections, and status come from `design::icons` and match the concept table. → [Icons and Illustrations · Concepts and Icons](ICONOGRAPHY.md#概念与图标)
24. Illustrations use only `GenerativeArt`, at most one per screen, and never in forbidden places. → [Icons and Illustrations · Illustrations](ICONOGRAPHY.md#插画)
25. Media: Cover for browsing, Contain for judging; decode at display size; selection frames sit outside the image; video and audio go only through the playback interface. → [Media Presentation · Thumbnails and Aspect Ratios](MEDIA.md#缩略图与比例), [Sizes](MEDIA.md#尺寸), [Selection and Multi-Selection](MEDIA.md#选择与多选), [Playback Backends](MEDIA.md#播放后端)

## Copy and Accessibility

26. All visible text goes through `t!()`, with both `en` and `zh-CN`; terminology follows the glossary; numbers, sizes, and times go through `crate::format`. → [Copy and Formatting · Terminology](WRITING.md#术语), [Data Formats](WRITING.md#数据格式)
27. Interactive elements are keyboard reachable, focus rings are visible, and icon buttons have accessible names and Tooltips. → [Interaction Guidelines · Keyboard and Accessibility](UX_GUIDELINES.md#键盘与无障碍)

## Verification

28. Affected routes and overlays are re-screenshotted with `ui_snapshot`: Light / Dark, `zh-CN` / `en`, 1280 wide and 960 × 700, compared line by line against the screen goals. → [Screen Goals](SCREENS.md)
29. `cargo test -p ui --test style_hygiene --test i18n` passes; new exceptions are written into the test's exception list with the reason.
