# AGENTS.md — `crates/ui`

Rules specific to `crates/ui`. Root `AGENTS.md` and `crates/AGENTS.md` apply as well; nothing here relaxes them.

Before designing or editing UI code, read the installed `gpui-kit` and `gpui-kit-design-guides` skills under `.agents/skills/` and the module contract in `docs/migration/modules/ui.md`.

## Dependency and seam boundaries

* **`gpui-kit` before custom code**: build every component from an existing `gpui_kit::component` widget, fall back to `gpui_kit::base` primitives when no widget fits, and write a custom `Element` only for Openflow-specific rendering the kit cannot express.
* **Single GPUI source**: import GPUI types through `gpui-kit` re-exports so `Entity`, `App`, `Window`, and `AnyElement` resolve to one GPUI version across `ui` and `library/*`. Do not add a parallel `gpui` dependency or any JS runtime (`gpui-shell`). After changing UI dependencies, verify with `cargo tree -d` that GPUI is not duplicated.
* **Leaf binary boundary**: direct workspace dependencies are restricted to `app`, `logging`, and approved `library/*` UI adapters. Never call into `workspace`, `canvas`, `agent`, `providers`, or `std::fs` directly; route all business commands, queries, and settings persistence through `app::AppHandle`.
* **Never invent APIs**: GPUI and GPUI Kit APIs evolve quickly. Search the pinned crate source or the `gpui-kit` skill references for exact signatures instead of translating React, CSS, or older GPUI examples by analogy.
* **Do not vendor upstream components**: compose `gpui_kit::component` widgets instead of copying or forking them into `crates/ui`. Drop down to `gpui_kit::base` or a custom `Element` only when behavior genuinely differs.

## Bootstrap, `Root`, and overlays

* Call `gpui_kit::init(cx)` once during application startup before constructing any component, and wrap each window's top-level view in GPUI Kit's `Root` so dialogs, sheets, popovers, notifications, and theming work.
* Route all dialogs, sheets, popovers, context menus, and notifications through `Root` / `Window` overlay APIs rather than hand-rolled z-index layers. `Escape` must dismiss the topmost overlay and return focus to its trigger.

## Render purity and state traps

* **Keep `render()` pure**: never mutate entity state, call `cx.notify()`, allocate new `Entity` or `FocusHandle` values, register `cx.subscribe` / `cx.observe`, or spawn tasks inside `render()`. Doing so causes redraw loops, leaked handles, or immediately dropped subscriptions.
* **Narrow ownership and notifications**: split unrelated UI state across focused entities rather than one monolithic view entity, and call `cx.notify()` on the narrowest owning entity after a coherent state transition.
* **No idle redraw loops**: never leave unconditional timers or animations dirtying windows when idle or unfocused. Keep frame work bounded and honor reduced-motion preferences.
* **Resync on lag or reopen**: on startup, panel reopen, or lagged `AppEvent` subscriptions, fetch a fresh snapshot from `app` instead of assuming incremental events are lossless.

## Identity, focus, and input

* **Stable `ElementId`**: every interactive, scrollable, or repeated element must use a stable domain-derived `ElementId` (such as a node ID, document ID, or static key), never a volatile list index or random value. Changing an `ElementId` across frames breaks click sequences, focus, and scroll offsets.
* **Prefer semantic components over clickable `div`s**: use `gpui-kit` controls whenever one already provides focus, keyboard navigation, disabled state, and accessibility.
* **Explicit focus and shortcuts**: hold a persistent `FocusHandle` on each interactive view entity. Bind shortcuts per platform (`Cmd` on macOS, `Ctrl` elsewhere) and let text/editor controls keep standard editing shortcuts.
* **Scroll and virtualization**: never nest scroll containers without a clear scroll owner. Use virtualized views (`VirtualList`, `List`, `DataTable`) for large collections and avoid constructing views for off-screen canvas nodes.

## Styling, theming, and copy

* **Avoid raw `px(...)` in layout**: use theme tokens and rem-based helpers (`p_2`, `gap_3`, `text_sm`) for layout spacing and typography, and never hardcode literal colors, shadows, or radii. Reserve `px(...)` for physical geometry (measured canvas coordinates, borders, raster frames).
* **Error and stage localization**: every visible string goes through `t!("area.component.item")` with `en` and `zh-CN` entries. Map every stable `AppError` code to `error.<code>` and `StageCode` to `task.stage.<code>`; render `external_message` as secondary quoted text below the localized message, never as a replacement.

## Openflow interaction and safety traps

* **Transient canvas drags**: during pointer drag, update only transient view preview state. Commit a single `MoveNodes` or `FinishGroupDrag` command on release, and discard preview on cancel.
* **Host-gated Markdown and media**: `TextView` links and media loading must go through host policies so rejected paths and unauthorized remote URIs render placeholders instead of hitting a default network loader.
* **Explicit destructive confirmation**: when `app` requires confirmation (deleting nodes, canvas files, assets, or sessions), prompt per operation naming the exact target and scope. Never provide an "approve all" option, and assert that cancel does not call `app`.
* **Privacy-safe UI logging**: log user action categories and durations at `debug`, frame-level diagnostics at `trace`, and never log prompts, replies, file paths, URLs, or secrets.

## UI testing

* Exercise views through GPUI's `TestAppContext` / `VisualTestContext` backed by fake `app` implementations. Test pointer, keyboard, focus, overlay dismissal, and cancel paths rather than only calling internal Rust helper methods.
* Add `insta` layout or screenshot snapshots only after a key view's structure has stabilized.
