# AGENTS.md — `crates/ui`

Rules specific to `crates/ui`. Root `AGENTS.md` and `crates/AGENTS.md` apply as well; nothing here relaxes them.

Before any UI work, load the `openflow-ui` skill (`.agents/skills/openflow-ui/SKILL.md`; read the file if your agent does not load skills) and find your task in the scenario index, [docs/design/README.md](../../docs/design/README.md#scenario-index). The Openflow design docs override the generic `gpui-kit-design-guides` where they differ. Read only the sections the routing table below points to, not the whole spec.

## Non-negotiable rules

Design system:

1. **Tokens only.** No literal colors, durations, easings, radii, shadows, font sizes or `px(...)` spacing. Values come from `AppTheme`, `StyleTokens` and `crate::motion`; `px(...)` is for physical geometry only (canvas coordinates, borders, raster frames).
2. **Read the theme through `AppTheme` only.** Never call `cx.theme()` in app code or shared components; only kit components read it.
3. **Reuse `crate::design`; never hand-roll a duplicate.** If a needed control, row, card, empty state or dialog is missing, add it to `src/design/` and to `COMPONENTS.md` instead of inlining it in a screen. `.hover(...)` / `.active(...)` belong only in `src/design/`.
4. **Kit first, never vendored.** Build shared components on `gpui_kit::component`, fall back to `gpui_kit::base`, and write a custom `Element` only for rendering the kit cannot express. Do not copy or fork upstream components.
5. **Arrow cursor.** Buttons, menu items, rows and cards keep the arrow; the pointing hand is for links only.
6. **Lightest overlay that works**, opened through `Root` / `Window` overlay APIs, never hand-rolled z-index layers. At most one modal; `Escape` closes the topmost overlay and returns focus to its trigger.
7. **Destructive actions.** Undoable deletes use hold-to-confirm plus an Undo toast; irreversible ones use an AlertDialog. Name the exact target and count, never offer "approve all", and assert that cancel does not call `app`.
8. **Motion through `crate::motion`**, with reduced motion handled by its transition policy. No unconditional timers or animation frames while idle, unfocused or paused.
9. **Icons from the concept map** (`design::icons`). Do not match on `IconName` per screen; illustrations use `GenerativeArt` or theme-paired curated studio art under `resources/art/` (paired light and dark variants, total asset budget ≤ 1 MiB enforced by unit tests, with `GenerativeArt` fallback), never uncurated bitmaps, mascots, or multicolor SVG.
10. **Respect the expressiveness budget.** E0 surfaces (settings, dialogs, menus, tables) get no gradient, generative art, `Display` / `Hero` type or celebration.
11. **Every state is designed:** loading, empty, error and disabled (with the reason in a tooltip or caption).
12. **Copy.** Every visible string goes through `t!("area.component.item")` with `en` and `zh-CN`. Map each stable `AppError` code to `error.<code>` and each `StageCode` to `task.stage.<code>`, and show `external_message` as secondary quoted text below the localized message. Format numbers, sizes and times with `crate::format`.
13. **Media.** Show user and project images through `MediaFrame` and decode at display size × scale factor (bundled static UI artwork in `resources/art/` is pre-sized for 2× display slots and cached by stable asset path via `AppAssets`). Video and audio go only through the playback interface. Markdown links and media loading go through host policies, so rejected or unauthorized URIs render placeholders.

GPUI and architecture:

14. **One GPUI.** Import GPUI through `gpui-kit` re-exports. Never add a parallel `gpui` or a JS runtime; after dependency changes, check `cargo tree -d`.
15. **Leaf binary.** Depend only on `app`, `logging` and approved `library/*` adapters. Route every business command, query and settings write through `app::AppHandle`; never use `std::fs`.
16. **Never invent APIs.** Look up exact signatures in the pinned crate source or the `gpui-kit` skill references; do not translate React, CSS or older GPUI by analogy.
17. **Bootstrap once:** `gpui_kit::init(cx)` at startup and GPUI Kit's `Root` around each window's top-level view.
18. **Pure `render()`.** Never mutate state, call `cx.notify()`, create entities or focus handles, subscribe, observe or spawn inside `render()`.
19. **Narrow entities, narrow notifications.** Split unrelated state, notify the owning entity after a coherent transition, and refetch an `app` snapshot after startup, panel reopen or lagged `AppEvent`s.
20. **Stable `ElementId`s** derived from domain IDs or static keys for every interactive, scrollable or repeated element; never list indices or random values.
21. **Focus and shortcuts.** Each interactive view holds a persistent `FocusHandle`. Use `Cmd` on macOS and `Ctrl` elsewhere, and let text and editor controls keep their editing shortcuts (`Cmd/Ctrl+B` is Bold inside the editor, not a panel toggle).
22. **One scroll owner.** Never nest scroll containers without one. Virtualize large collections (`VirtualList`, `List`, `DataTable`), and never build views for off-screen canvas nodes.
23. **Transient canvas drags.** Update only preview state while dragging, commit one `MoveNodes` / `FinishGroupDrag` on release and discard on cancel.
24. **Privacy-safe logging.** Log action categories and durations at `debug` and frame diagnostics at `trace`. Never log prompts, replies, file paths, URLs or secrets.
25. **UI tests** go through `TestAppContext` / `VisualTestContext` with a fake `app`, covering pointer, keyboard, focus, overlay dismissal and cancel paths. Add `insta` snapshots only once a view's structure is stable.

## Before you report a UI change done

Regenerate `ui_snapshot` for the affected routes and overlays (Light and Dark, `zh-CN` and `en`, 1280 wide and `--size 960x700`) and compare them with [SCREENS.md](../../docs/design/SCREENS.md). The `style_hygiene` and `i18n` tests cover the token and copy rules; run them only when the user asks. The code review that root `AGENTS.md` requires after every change must apply [REVIEW_CHECKLIST.md](../../docs/design/REVIEW_CHECKLIST.md) to UI diffs.

* Every new or changed shared component in `src/design/` has a story in the interactive component gallery ([crates/ui/README.md](README.md#interactive-component-gallery)): update `CATALOG`, the preview and the property controls in `src/design/playground.rs`, and add the component to `COMPONENTS.md`, in the same change.

## Where to read (in `docs/design/`)

| When you are… | Read |
| --- | --- |
| Not sure which rule applies | [README.md scenario index](../../docs/design/README.md#scenario-index) |
| Building or restructuring a page | [LAYOUT.md page archetypes](../../docs/design/LAYOUT.md#page-archetypes), then the route's row in [SCREENS.md](../../docs/design/SCREENS.md) |
| Choosing or adding a shared component | [COMPONENTS.md shared components](../../docs/design/COMPONENTS.md#shared-components) |
| Choosing feedback or an overlay | [UX_GUIDELINES.md component selection](../../docs/design/UX_GUIDELINES.md#component-selection) |
| Using color, type, radius or elevation | [DESIGN_LANGUAGE.md color](../../docs/design/DESIGN_LANGUAGE.md#color) and the sections after it; exact values in [DESIGN_SPEC.md](../../docs/design/DESIGN_SPEC.md) |
| Adding motion | [DESIGN_LANGUAGE.md motion](../../docs/design/DESIGN_LANGUAGE.md#motion) |
| Making a hero, empty state or celebration | [DESIGN_LANGUAGE.md expressiveness levels](../../docs/design/DESIGN_LANGUAGE.md#expressiveness-tiers) |
| Using icons or illustration | [ICONOGRAPHY.md concepts and icons](../../docs/design/ICONOGRAPHY.md#concepts-and-icons) |
| Showing images, video or audio | [MEDIA.md](../../docs/design/MEDIA.md) |
| Building search, lists, multi-select, drag and drop, undo, shortcuts, tasks or errors | [PATTERNS.md](../../docs/design/PATTERNS.md) |
| Writing copy, numbers or dates | [WRITING.md](../../docs/design/WRITING.md) |
| Reviewing a UI diff | [REVIEW_CHECKLIST.md](../../docs/design/REVIEW_CHECKLIST.md) |
| Checking the module contract | `docs/architecture/modules/ui.md` |
