# theme work order

## 1. Overview

`theme` is the single source of appearance for the desktop interface: it composes a visual style (`StyleTokens`), a palette (two `ColorTokens` sets, Light and Dark, in `ColorPalette`) and a light/dark mode (`ResolvedMode`) into an immutable `AppTheme`, mounts it as GPUI global state, and projects it onto the GPUI Kit component theme. `ui`, `library/node-graph` and `library/rich-text` read colors, radii, spacing, font sizes and shadows only from here and do not define their own. Interfaces, values, contracts and acceptance follow the [theme module spec](../../architecture/modules/theme.md); this document only explains how to build it; anything the spec leaves out is listed in [§8 Open questions](#8-open-questions), and implementers must not invent interfaces.

Terms used in this document:

| Term | Meaning |
|---|---|
| Token name | The path of a Figma variable name after removing the first segment prefix, such as `surface/canvas` or `text/muted`. External palette files, contrast rules and `PaletteError` all use it to refer to colors. |
| Token order | The order of the 30 token names from top to bottom in the [spec › semantic colors](../../architecture/modules/theme.md#semantic-colors) table, pinned by T4's `COLOR_TOKEN_NAMES`. |
| Contrast rule table | The table with the three columns "foreground, background, minimum ratio" in [spec › acceptance and tests](../../architecture/modules/theme.md#acceptance-and-tests), pinned by T5's `CONTRAST_RULES`. |
| Kit theme | `gpui_kit::component::Theme` (source `gpui-component-0.12.0/src/theme/mod.rs` line 162), not `gpui_kit::base::Theme`. See the pitfalls in T9. |

## 2. Implementer rules

1. Work in a separate git worktree based on the `rust` branch. Modify only the paths listed in this task's "Files" section; when another file must change, stop and report.
2. Write no comments in code (`//`, `///`, `//!`, `/* */`), and no `#` comments in TOML manifests either. Attributes such as `#[expect(..., reason = "...")]` are not comments, but this package needs no lint suppression at all.
3. Production code bans `unwrap()`, `expect()`, `panic!`, `unreachable!`, `todo!`, `unimplemented!`, `unsafe`, and indexing that may go out of bounds (use `get`, iterators, `zip`). Test code may use `unwrap()` and `assert!`.
4. Use only the dependencies declared in T1. Add no dependencies and do not introduce `gpui`, `gpui-pre`, `gpui-component` or `gpui-base` separately: import all GPUI types through `gpui_kit`.
5. `library/` packages do not depend on `logging`, `types` or any package under `crates/`, and use `tracing` macros directly (`tracing::debug!`, `tracing::warn!`) with structured fields and without overriding the default target. Do not use `println!`, `eprintln!` or `dbg!`.
6. This package produces no interface copy. `PaletteError`'s `Display` outputs only the English phrases given by the spec and never echoes input; interface copy is mapped by `ui` per [§7 UI localization handoff](#ui-localization-handoff).
7. Do not read or write the file system, and do not create threads or an async runtime. External palettes are passed in as strings. In tests only `insta` writes snapshots.
8. When matching this package's own enums, list every variant and write no `_` arm (except `matches!` in tests).
9. Do not `use gpui_kit::component::*` or `use gpui_kit::base::*` inside this package: both export `ColorTokens`, `RadiusTokens` and `Theme`, which conflict with same-named types in this package. Import by name, one at a time.
10. Run the commands in each task's "Completion criteria" after finishing it. Intermediate tasks only require `cargo build` and that task's tests to pass; `cargo clippy -- --deny warnings` runs at the final acceptance in §7 (the reason is the intermediate warnings in §3). Use debug builds only, with the single exception of the timing test with `--release` in T7.
11. Before writing code, read the `master` files listed for the task with `git -C <main checkout path> show master:<path>`, reading only behavior and not copying TypeScript.

## 3. Dependency graph and parallelism

Dependencies:

- T2, T3 and T4 need T1.
- T5 needs T1, T2 and T4.
- T6 needs T1 and T2.
- T7 needs T2, T3, T4 and T5.
- T8 needs T4, T5, T6 and T7.
- T9 needs T1 (`apply_to_kit` implementation), T4 and T7 (tests use the real theme).
- T10 needs T8 and T9.

| Wave | Parallel within the wave | Must be merged before starting | Delivered by this wave |
|---|---|---|---|
| 1 | T1 scaffolding and contract types | none | workspace dependencies in the root manifest, `Cargo.lock`, crate manifest and root files, all contract types, `apply_to_kit`, compilable empty files for each module. |
| 2 | T2 color math, T3 style tokens, T4 built-in palettes | T1 | implementations of `color.rs`, `style.rs` and `palette.rs`. Each writes one file. |
| 3 | T5 contrast, T6 light/dark modes and preferences | T2, T4 | implementations of `contrast.rs` and `appearance.rs`, and `tests/preference.rs`. |
| 4 | T7 theme composition | T3, T5 | the `app_theme.rs` implementation and snapshots. |
| 5 | T8 registry and external palettes, T9 Kit projection tests | T6, T7 | `registry.rs`, `tests/registry.rs`, fixtures; tests for `kit.rs`. |
| 6 | T10 example window | T8, T9 | `examples/gallery.rs`. |

File ownership: each task writes only the paths in its "Files" section. The root `Cargo.toml`, `Cargo.lock`, `library/theme/Cargo.toml`, `library/theme/src/theme.rs` and `library/theme/src/contracts.rs` are modified only by T1; `contracts.rs` re-exports each module with globs, so public items added by later tasks are exported automatically and it is not changed again. After T1, whoever needs to change these five files stops and reports to the module owner. The module owner merges each wave's branches at the end of the wave, runs that wave's task completion criteria, and after T10 merges runs the [§7 final acceptance](#7-final-acceptance).

Serialization requirement for `Cargo.lock`: T1 syncs the latest `Cargo.lock` on the `rust` branch before updating the lock file, and serializes with other modules' lock-file tasks (such as `workspace` and `canvas`), with the later merger syncing the already merged lock file first.

Intermediate warnings: the `pub(crate)` functions and constants added by T2, T4 and T5 have no callers until later waves. Between their merge and T8's merge, `cargo build -p theme` may report `dead_code` warnings (for example `color.rs`'s `mix_srgb` has no non-test caller before T7, and `contrast.rs`'s `contrast_failures` before T8). Do not suppress them with `#[allow]`, `#[expect]` or a `_` prefix; after T8 merges, `cargo build -p theme` must have zero warnings.

### Interfaces with node-graph and rich-text

The work orders for `library/node-graph` and `library/rich-text` both have **this work order's T1** as a prerequisite. T1 is the only task that modifies the root `Cargo.toml`: it has already registered `gpui-kit`, `theme`, `node-graph`, `rich-text` and the shared third-party dependencies in `[workspace.dependencies]`. Those two work orders only modify their own `library/<package>/Cargo.toml` (for example writing `theme.workspace = true`, `gpui-kit.workspace = true`) and do not modify the root `Cargo.toml` again; when a dependency is needed that the root manifest lacks, stop and report to the theme module owner.

After T1 merges, both packages can write code against the types T1 defines (`AppTheme`, `ColorTokens`, `StyleTokens`, `Elevation`) and build their own fake `ColorTokens` values for unit tests. Tests needing real values wait for the corresponding task to merge; the way to obtain the real theme is `ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)` (T8). Per the spec, both packages read the global `AppTheme` every frame (`cx.global::<AppTheme>()`) and do not cache a copy.

| Consumer | Purpose | Tokens or interfaces | Providing task |
|---|---|---|---|
| node-graph | canvas grid | `style.canvas.grid_size`, `style.canvas.grid_dot` | T3 |
| node-graph | canvas grid | `colors.canvas.grid` | T4 |
| node-graph | edges | `colors.canvas.edge`, `colors.canvas.edge_active` | T4; under an accent override `edge_active` is derived by T7 |
| node-graph | edge width | `style.canvas.edge_width`, `style.canvas.edge_active_width` | T3 |
| node-graph | ports | `colors.canvas.port` | T4 |
| node-graph | node surface | `colors.surface.node`, `colors.border.default`, `colors.border.subtle`, `colors.border.focus`, `colors.state.selected` | T4; under an override `border.focus` and `state.selected` are derived by T7 |
| node-graph | node surface | `style.space.node_padding`, `style.border.width`, `style.radius.md` | T3 |
| node-graph | node surface | `AppTheme::shadow(Elevation::Node)` (the last item is an inset highlight under Tactile), `AppTheme::top_highlight()` | T7 |
| rich-text | body text | `colors.text.primary`, `colors.text.secondary`, `colors.text.muted` | T4 |
| rich-text | body font size | `style.font.size_md` | T3 |
| rich-text | links | `colors.accent.text` | T4; derived by T7 under an override |
| rich-text | emphasis and highlight | `colors.accent.default`, `colors.accent.subtle` | T4; derived by T7 under an override |
| rich-text | table and code block borders | `colors.border.default` | T4 |
| rich-text | selection | `colors.state.selected` | T4; derived by T7 under an override |
| rich-text | code blocks | `colors.surface.sunken` | T4 |
| both | global theme type and `Global` implementation | `AppTheme`, `impl gpui_kit::Global for AppTheme` | T1 |
| both | real theme | `ThemeRegistry::with_builtins`, `ThemeRegistry::resolve` | T8 |


## 4. Final file tree

| Repository-root path | Responsibility |
|---|---|
| `Cargo.toml` | workspace: add path dependencies for the three `library/` packages and shared third-party dependencies. |
| `Cargo.lock` | record the resolution of dependencies added by T1. |
| `library/theme/Cargo.toml` | crate manifest, library root at `src/theme.rs`. |
| `library/theme/src/theme.rs` | private module declarations, `pub mod contracts;` and `pub use contracts::*;`. |
| `library/theme/src/contracts.rs` | glob re-exports of each module's public items, the entry point for reviewing the public interface. |
| `library/theme/src/style.rs` | `StyleTheme`, `StyleTokens` and its eight substructures, the static values of both styles and `for_style`. |
| `library/theme/src/palette.rs` | `PaletteId`, `ColorPalette`, `ColorTokens` and its eight color groups, token order, the three built-in palettes. |
| `library/theme/src/color.rs` | in-crate color math: hex parsing and formatting, contrast, sRGB mixing, lightness adjustment, the `accent_override` serde adapter. |
| `library/theme/src/contrast.rs` | `ContrastFailure`, the contrast rule table and the check function. |
| `library/theme/src/appearance.rs` | `AppearanceMode`, `ResolvedMode`, `ThemePreference`. |
| `library/theme/src/app_theme.rs` | `Elevation`, `AppTheme`, composition, accent override, shadows and the top inset highlight. |
| `library/theme/src/registry.rs` | `ThemeRegistry`, `PaletteFormat`, `PaletteError`, external palette loading and preference resolution. |
| `library/theme/src/kit.rs` | `apply_to_kit` and Kit projection tests. |
| `library/theme/src/snapshots/` | snapshots generated by `insta` for the `palette.rs` and `app_theme.rs` unit tests; never edit by hand. |
| `library/theme/tests/style.rs` | integration tests for style tokens. |
| `library/theme/tests/preference.rs` | integration tests for light/dark resolution and `ThemePreference` compatibility. |
| `library/theme/tests/registry.rs` | integration tests for the registry, external palettes and preference resolution. |
| `library/theme/tests/snapshots/` | snapshots generated by `insta` for integration tests; never edit by hand. |
| `library/theme/tests/fixtures/palette.json` | a valid external palette (JSON), using Graphite values with unknown fields. |
| `library/theme/tests/fixtures/palette.toml` | a valid external palette (TOML), using Tide values with unknown fields. |
| `library/theme/examples/gallery.rs` | a window example for manually reviewing both styles, three palettes, light/dark and follow-system. |

## 5. Architecture sketch

```mermaid
flowchart LR
  pref["appearance.rs<br/>ThemePreference"] --> reg["registry.rs<br/>ThemeRegistry::resolve"]
  sys["system appearance read by the caller<br/>Option&lt;ResolvedMode&gt;"] --> reg
  style["style.rs<br/>StyleTokens::for_style"] --> reg
  pal["palette.rs<br/>built-in palettes"] --> reg
  ext["external JSON/TOML strings"] --> load["registry.rs<br/>load_palette"]
  load --> con["contrast.rs<br/>contrast_failures"]
  load --> reg
  reg --> app["app_theme.rs<br/>AppTheme::resolve"]
  color["color.rs<br/>color math"] --> app
  color --> con
  color --> load
  app --> global["cx.set_global(AppTheme)"]
  app --> kit["kit.rs<br/>apply_to_kit → Kit Theme"]
```

This package has no ports, no fake implementations and no adapters: the system appearance and external palettes are both passed in by value by the caller (`Option<ResolvedMode>`, `&str`), and file discovery and reading are done by `ui` through `app`.

`ui` reads the system appearance before the first frame, calls `ThemeRegistry::resolve` to obtain `AppTheme`, mounts it with `cx.set_global`, and then refreshes the Kit theme in the two-step order defined by T9. When the preference or system appearance changes, it resolves and replaces the theme as a whole. `library/` control packages read the global `AppTheme` every frame. The three layers do not reference each other: `style.rs` contains no colors and `palette.rs` contains no geometry; the shadow geometry parameters come from `StyleTokens` and the colors from `ColorTokens`, and the two meet only in `AppTheme`.

## 6. Tasks

### T1 Scaffolding and contract types

- **Purpose**　Pin the root manifest, lock file, crate root, public re-exports and all contract types shared across tasks in one pass, so that later tasks each write one file in parallel, and node-graph and rich-text can code against the types before this package's implementation is complete.
- **Prerequisites**　None. `library/theme/` does not exist yet on the `rust` branch; `library/node-graph` and `library/rich-text` already exist as empty crates.
- **Files**

| Path | Action | Notes |
|---|---|---|
| `Cargo.toml` | Modify | Append the dependency block below at the end of `[workspace.dependencies]` (after `ui = { path = "crates/ui" }`), leaving everything else unchanged. |
| `Cargo.lock` | Modify | Generated by cargo; do not edit by hand. |
| `library/theme/Cargo.toml` | Create | Full content in Interfaces. |
| `library/theme/src/theme.rs` | Create | crate root. |
| `library/theme/src/contracts.rs` | Create | public re-exports. |
| `library/theme/src/style.rs` | Create | definitions of `StyleTheme`, `StyleTokens` and the eight substructures. |
| `library/theme/src/palette.rs` | Create | definitions of `PaletteId`, `ColorPalette`, `ColorTokens` and the eight color groups. |
| `library/theme/src/appearance.rs` | Create | `AppearanceMode`, `ResolvedMode` and their `Display`. |
| `library/theme/src/app_theme.rs` | Create | `Elevation`, `AppTheme` and the `Global` implementation. |
| `library/theme/src/contrast.rs` | Create | `ContrastFailure`. |
| `library/theme/src/registry.rs` | Create | `PaletteFormat`, `PaletteError`. |
| `library/theme/src/kit.rs` | Create | `apply_to_kit`, `install`. |
| `library/theme/src/color.rs` | Create | empty file. |

- **Interfaces**

  The dependency block appended to the root `Cargo.toml` (versions verified on crates.io on 2026-12-07; `serde`, `serde_json`, `thiserror`, `tracing` and `insta` are already in the lock file and reuse 1.0.229, 1.0.154, 2.0.21, 0.1.44 and 1.49.0 respectively; `toml` is new, with 1.2.3 as the latest that day; `markdown`, `html5ever`, `markup5ever_rcdom` and `unicode-segmentation` are for rich-text and are already non-optional dependencies of gpui-base, adding no new packages):

  ```toml
  theme = { path = "library/theme" }
  node-graph = { path = "library/node-graph" }
  rich-text = { path = "library/rich-text" }
  markdown = { version = "=1.0.0", default-features = false }
  html5ever = "=0.27.0"
  markup5ever_rcdom = "=0.3.0"
  unicode-segmentation = "1.12"
  gpui-kit = { version = "=0.12.0", default-features = false, features = ["gpui-pre", "component", "x11"] }
  insta = "1"
  serde = { version = "1", features = ["derive"] }
  serde_json = "1"
  thiserror = "2"
  toml = { version = "1", default-features = false, features = ["std", "serde", "parse"] }
  tracing = "0.1"
  ```

  The full content of `library/theme/Cargo.toml`:

  ```toml
  [package]
  name = "theme"
  version.workspace = true
  edition.workspace = true
  license.workspace = true
  publish.workspace = true

  [lib]
  path = "src/theme.rs"

  [dependencies]
  gpui-kit.workspace = true
  serde.workspace = true
  serde_json.workspace = true
  thiserror.workspace = true
  tracing.workspace = true

  [dev-dependencies]
  gpui-kit = { workspace = true, features = ["test-support"] }
  insta.workspace = true
  toml.workspace = true
  ```

  `toml` is used by tests only in T1; to avoid an unused dependency warning from `cargo build`, T1 puts it in `[dev-dependencies]`, and T8 moves it to `[dependencies]` when implementing `load_palette`. This is the only change to `Cargo.toml` allowed outside T1 in this package, and it adds no dependency.

  `src/theme.rs` is, in order: `mod app_theme;`, `mod appearance;`, `mod color;`, `mod contrast;`, `mod kit;`, `mod palette;`, `mod registry;`, `mod style;`, `pub mod contracts;`, `pub use contracts::*;`.

  `src/contracts.rs` has only seven lines of glob re-exports: `pub use crate::{app_theme::*, appearance::*, contrast::*, kit::*, palette::*, registry::*, style::*};` (it may be split into seven lines). `color` is no longer exported, as it contains only in-crate items.

  Type definitions in each file are copied from [spec › contracts](../../architecture/modules/theme.md#contracts), with the derives and implementations needed for compilation added:

  | File | Definitions | Additions relative to the spec |
  |---|---|---|
  | `style.rs` | `StyleTheme` (derives, `#[serde(rename_all = "snake_case")]`, `#[non_exhaustive]`, `#[default] Precision` per the spec); `StyleTokens` and `RadiusTokens`, `BorderTokens`, `SpaceTokens`, `FontTokens`, `ElevationTokens`, `HighlightTokens`, `MaterialTokens`, `CanvasStyleTokens` | substructure fields are in the sketch below, all `pub` with type `Pixels`. All nine structures derive `Clone, Debug, PartialEq` (`PartialEq` is for T7's style comparison, see [§8 item 3](#8-open-questions)). |
  | `palette.rs` | `PaletteId` (with `Default` as `graphite`), `ColorPalette`, `ColorTokens`, `SurfaceColors`, `TextColors`, `BorderColors`, `AccentColors`, `StateColors`, `StatusColors`, `CanvasColors`, `EffectColors` | the nine color structures derive `PartialEq` in addition to the spec's `Clone, Debug`, for test comparisons. Field names and types follow the spec, and the color type is `gpui_kit::Hsla`. |
  | `appearance.rs` | `AppearanceMode`, `ResolvedMode` | `ResolvedMode` implements `std::fmt::Display`: `Light` writes `light`, `Dark` writes `dark`. `PaletteError`'s `#[error("missing token {mode}:{token}")]` depends on it. |
  | `app_theme.rs` | `Elevation`, `AppTheme`, `impl gpui_kit::Global for AppTheme {}` | none. |
  | `contrast.rs` | `ContrastFailure` | derives `Clone, Debug, PartialEq` (`PaletteError` derives `Debug` and needs it). Fields per the spec. |
  | `registry.rs` | `PaletteFormat`, `PaletteError` | per the spec, with `#[error]` text verbatim. `ThemeRegistry` is defined by T8 and not written in T1, avoiding unread-private-field warnings. |
  | `kit.rs` | `pub fn apply_to_kit(theme: &AppTheme, kit: &mut gpui_kit::component::Theme)`; `pub fn install(theme: AppTheme, cx: &mut gpui_kit::App)` | see below. |

  ```rust
  pub struct RadiusTokens { pub xs: Pixels, pub sm: Pixels, pub md: Pixels, pub lg: Pixels, pub full: Pixels, pub panel: Pixels }
  pub struct BorderTokens { pub width: Pixels, pub divider_width: Pixels, pub control_width: Pixels, pub panel_outline: Pixels }
  pub struct SpaceTokens { pub panel_gap: Pixels, pub panel_inset: Pixels, pub panel_padding: Pixels, pub section_gap: Pixels, pub control_height: Pixels, pub control_padding_x: Pixels, pub control_gap: Pixels, pub node_padding: Pixels, pub row_height: Pixels }
  pub struct FontTokens { pub size_sm: Pixels, pub size_md: Pixels, pub size_lg: Pixels }
  pub struct ElevationTokens { pub panel_blur: Pixels, pub panel_y: Pixels, pub panel_spread: Pixels, pub popover_blur: Pixels, pub popover_y: Pixels, pub popover_spread: Pixels, pub node_blur: Pixels, pub node_y: Pixels, pub control_blur: Pixels, pub control_y: Pixels }
  pub struct HighlightTokens { pub offset_y: Pixels }
  pub struct MaterialTokens { pub backdrop_blur: Pixels }
  pub struct CanvasStyleTokens { pub grid_size: Pixels, pub grid_dot: Pixels, pub edge_width: Pixels, pub edge_active_width: Pixels }
  ```

  The fields correspond one to one with the `Rust field` column of [spec › value comparison](../../architecture/modules/theme.md#value-reference), in the same order as the table.

  `apply_to_kit` assigns field by field per the complete mapping table in [spec › contracts](../../architecture/modules/theme.md#contracts), leaving chart colors and base colors not listed at the Kit defaults. `install` runs `cx.set_global(theme.clone())`, then `Theme::change(mode, None, cx)`, then `Theme::update(cx, |kit| apply_to_kit(&theme, kit))`; `ThemeMode` is imported from `gpui_kit::component::ThemeMode`. Color fields live on `ThemeColor`, written directly through `Theme`'s `DerefMut` as `kit.background = ...`.

- **Steps**
  1. Sync the latest `Cargo.lock` on the `rust` branch.
  2. Append the dependency block to the root `Cargo.toml`.
  3. Create `library/theme/Cargo.toml`, `src/theme.rs` and `src/contracts.rs`.
  4. Create the definitions in the seven module files per the table above and the empty `color.rs`.
  5. Run `cargo build -p theme`, generating the lock file changes; then run `cargo test -p theme --no-run` so that dev dependencies (the `test-support` feature, `insta`) enter the lock file.
  6. Inspect `git diff Cargo.lock`: only the `gpui-kit` family, the `toml` family and their transitive dependencies are added, and no existing package is upgraded.
  7. Run the dependency graph checks in the completion criteria.
- **Caveats and pitfalls**
  - Do not run `cargo update`. If a build tries to upgrade an existing package, restore it with `cargo update -p <package> --precise <original lock version>`.
  - `gpui-kit` depends on `gpui-pre =0.3.15` (named `gpui` inside the Kit). crates.io already has `gpui-pre 0.3.16`, but the Kit pins `=0.3.15`; do not add `gpui-pre` or `gpui` separately, otherwise two copies of GPUI appear.
  - With Kit default features off, `assets` (icon and font resources) and `web-threads` are excluded. Neither this package nor the example needs them; when `ui` needs them, add the feature in its own manifest rather than changing the root manifest.
  - Existing business crates write versions such as `serde` directly in their own manifests, and this task does not change them; workspace dependencies are only for `library/` packages.
  - The first build compiles the whole GPUI stack and takes a long time. Linux needs system development libraries such as X11, Wayland, xkbcommon and fontconfig; macOS does not need Xcode's Metal compiler (the Kit enables `runtime_shaders`).
  - `ThemePreference` is not defined in T1: its serde adapter is in T2, and the type is written into `appearance.rs` by T6.
  - Logging: none, this task only declares types, and `apply_to_kit` is a synchronous assignment with no failure path. i18n: each `PaletteError` variant is localized by `ui`, keys in [§7 UI localization handoff](#ui-localization-handoff); this package holds no copy.
- **Tests**　No new tests.
- **Completion criteria**
  - `cargo build -p theme --locked` exits 0 with no warnings.
  - `cargo metadata --locked --format-version 1 --no-deps` exits 0 (confirming the root manifest is still valid and the lock file matches the manifests).
  - `cargo metadata --locked --format-version 1 | jq -r '[.packages[] | select(.name == "gpui-pre")] | map(.version) | join(",")'` outputs exactly `0.3.15`.
  - `cargo tree -d --workspace -e normal,dev | grep -E '^gpui'` has no output (no duplicate GPUI family packages).
  - `cargo metadata --locked --format-version 1 --no-deps | jq -r '.packages[] | select(.name == "theme") | .dependencies[] | select(.path != null) | .name'` has no output.

### T2 Color math

- **Purpose**　Implement hex, contrast, mixing and lightness adjustment in one place, so that contrast checks, accent overrides, external palette parsing and preference serialization use the same rules; separate implementations would let the same color reach different conclusions along different paths.
- **Prerequisites**　T1's empty `color.rs` and `ResolvedMode`.
- **Files**　Modify `library/theme/src/color.rs` (write the whole file).
- **Interfaces** (all crate-internal items)

  | Item | Signature | Behavior |
  |---|---|---|
  | Parsing | `pub(crate) fn parse_hex_color(text: &str) -> Option<Rgba>` | Accepts only `#` plus 6 or 8 ASCII hex digits (either case), without trimming whitespace. For 6 digits alpha is 1. Everything else returns `None`. |
  | Formatting | `pub(crate) fn format_hex_rgb(color: Rgba) -> String` | Outputs lowercase `#rrggbb`, with each channel `(c * 255.0).round()` clamped to 0–255, dropping alpha. |
  | Contrast | `pub(crate) fn contrast_ratio(foreground: Hsla, background: Hsla) -> f32` | WCAG 2.x: linearize channels with the 0.04045 threshold, relative luminance `0.2126 R + 0.7152 G + 0.0722 B`, ratio `(L1 + 0.05) / (L2 + 0.05)` with L1 the larger. When foreground alpha is below 1, composite it onto the background first. When background alpha is below 1, composite the background onto pure white and pure black respectively, compute both ratios and take the smaller. |
  | Mixing | `pub(crate) fn mix_srgb(color: Rgba, other: Rgba, weight: f32) -> Rgba` | Per channel on sRGB encoded values, `color * weight + other * (1 - weight)`, with alpha 1. Equivalent to CSS `color-mix(in srgb, color weight, other)`. |
  | Lightness adjustment | `pub(crate) fn raise_contrast(color: Hsla, backgrounds: &[Hsla], minimum: f32, mode: ResolvedMode) -> Hsla` | If `color`'s `contrast_ratio` against every background is at least `minimum`, return it as-is. Otherwise decrease HSL lightness by 0.01 per step for `Light` and increase it by 0.01 per step for `Dark` (clamped to 0–1), recomputing each step, for at most 100 steps, returning at the first step where all pass; after 100 steps return the last step's color (where lightness has reached 0 or 1). Hue, saturation and alpha are unchanged. |
  | serde adapter | `pub(crate) mod accent_hex`, containing `pub(crate) fn serialize<S: Serializer>(value: &Option<Rgba>, serializer: S) -> Result<S::Ok, S::Error>` and `pub(crate) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Rgba>, D::Error>` | For `#[serde(with = "crate::color::accent_hex")]`. `Some` writes the `format_hex_rgb` string, `None` writes `null`. Reading `null` gives `None`; reading a string accepts only exactly 7 characters of `#rrggbb` (through `parse_hex_color`), and an invalid string falls back to `None` rather than failing the whole preference read. |
  | Test helper | `#[cfg(test)] pub(crate) fn hex_string(color: Hsla) -> String` | Converts the color to `Rgba` and outputs lowercase `#rrggbb` with rounding, and `#rrggbbaa` when the rounded alpha is not 255. Used by this file's tests and snapshots and by T7's tests and snapshots. |

- **Steps**
  1. Write `parse_hex_color` and `format_hex_rgb`.
  2. Write relative luminance, compositing and `contrast_ratio`.
  3. Write `mix_srgb` and `raise_contrast`.
  4. Write the `accent_hex` module and `hex_string`.
  5. Write the unit tests below.
- **Caveats and pitfalls**
  - GPUI's `Rgba` has its own serde, writing `#rrggbbaa` and accepting `#rgb`; `Rgba::try_from(&str)` also trims whitespace. Neither satisfies the contract (preferences write `#rrggbb`, external palettes accept only `#rrggbb` and `#rrggbbaa`), so always use this file's functions and never GPUI's parsing or serde.
  - `impl Debug for Rgba` and `From<Rgba> for u32` truncate (`as u32`) instead of rounding and can differ by 1 after a round trip through `Hsla`; formatting and test comparisons use only this file's functions.
  - Convert between `Hsla` and `Rgba` with GPUI's `From` implementations; `Hsla::alpha(a)` returns a new value with the alpha replaced.
  - `parse_hex_color` computes channel values as `byte as f32 / 255.0`, the same as `gpui_kit::rgba`, so the same hex value in external and built-in palettes yields equal `Hsla` (T8's tests depend on this).
  - Mixing works on sRGB encoded values without linearizing first, matching `color-mix(in srgb, ...)` in `registerAppearance` of `master:apps/web/src/lib/appearance.ts`.
  - Logging: none, pure functions, the caller handles results. i18n: none, `accent_hex` errors are returned to `ui` only when deserialization fails, and `ui` treats it as a preference read failure and does not display that text.
- **Tests** (`#[cfg(test)] mod tests` at the end of `color.rs`)

  | Test name | Assertions |
  |---|---|
  | `hex_parser_accepts_only_six_or_eight_digits` | Accepts `#409eff`, `#409EFF`, `#00000080`; rejects `409eff`, `#fff`, `#ffff`, ` #409eff`, `#409eff `, `#40 9eff`, `#gggggg`, `#409eff0` and the empty string. |
  | `hex_format_rounds_channels` | `format_hex_rgb(parse_hex_color("#409eff"))` is `#409eff`; for every gray value `v` from 0 to 255, formatting still gives `#vvvvvv` after `Rgba → Hsla → Rgba`. |
  | `contrast_matches_wcag_reference` | White against black is 21.0 (within 0.01); `#1A1A1A` against `#FFFFFF` is 17.40 (within 0.01, the spec's Graphite Light value); `#00000080` against `#FFFFFF` differs from `#808080` against `#FFFFFF` by at most 0.06 (alpha 0x80 is 128/255, not exactly 0.5, with a theoretical difference of 0.0547). |
  | `translucent_background_uses_worse_case` | The result for foreground `#000000` on background `#FFFFFF80` equals the ratio of foreground `#000000` against "`#FFFFFF80` composited onto pure black". |
  | `translucent_foreground_and_background_use_worst_case` | When foreground and background are both translucent, the result equals the smaller of the two ratios of the foreground composited onto "background composited onto white" and "background composited onto black". |
  | `srgb_mix_matches_color_mix` | `#409eff` mixed 0.8 with black is `#337ecc`, and mixed 0.8 with white is `#66b1ff`. |
  | `raise_contrast_moves_lightness_until_minimum` | `#ffff00` adjusted as `Light` against `#FFFFFF` and `#F3F3F3` reaches at least 4.5 against both with lower lightness than the original; `#000080` adjusted as `Dark` against `#161616` reaches at least 4.5; the already passing `#1A1A1A` against `#FFFFFF` is returned as-is. |
  | `accent_hex_serde_writes_rrggbb` | Define a test struct with a `#[serde(with = "super::accent_hex", default)]` field: `Some(#409eff)` serializes to `"#409eff"` and `None` to `null`; reading `"#409EFF"` gives `Some`, reading `"#409eff80"`, `"#fff"` or `"409eff"` gives `None`, and reading `null` gives `None`. |

- **Completion criteria**　`cargo test -p theme --lib color::tests` reports 8 passed, 0 failed; `cargo build -p theme` exits 0 (the `dead_code` warnings described in §3 are allowed).

### T3 Style tokens

- **Purpose**　Provide all the values of both visual styles so that controls and the self-drawn canvas take values only from tokens; a single wrong value makes Figma and the interface disagree.
- **Prerequisites**　T1's `StyleTheme`, `StyleTokens` and the eight substructures.
- **Files**　Modify `library/theme/src/style.rs` (append after T1's definitions); create `library/theme/tests/style.rs`; `insta` generates `library/theme/tests/snapshots/style__style_tokens_match_spec_tables.snap`.
- **Interfaces**
  - `static PRECISION: StyleTokens` and `static TACTILE: StyleTokens` (module-private), with each field taken from the Precision and Tactile columns of [spec › value comparison](../../architecture/modules/theme.md#value-reference), in pixels, using `gpui_kit::px` (`const fn`). `default_size`: `Size::Small` for Precision and `Size::Medium` for Tactile (`gpui_kit::component::Size`), corresponding to the default tiers `sm` and `md` in [spec › size tiers](../../architecture/modules/theme.md#size-tiers).
  - `impl StyleTokens { pub fn for_style(style: StyleTheme) -> &'static StyleTokens }`: an exhaustive `match` returning `&PRECISION` for `Precision` and `&TACTILE` for `Tactile`. Callers: T7, T8, `ui`, node-graph, rich-text.

  ```rust
  impl StyleTokens {
      pub fn for_style(style: StyleTheme) -> &'static StyleTokens {
          match style {
              StyleTheme::Precision => &PRECISION,
              StyleTheme::Tactile => &TACTILE,
          }
      }
  }
  ```

- **Steps**
  1. Write the two static values and `for_style` in `style.rs`.
  2. Create `tests/style.rs` and write the tests below.
  3. Run the tests to generate snapshots, review them line by line against the spec's value tables, then commit the snapshots.
- **Caveats and pitfalls**
  - Write negative values as in the table (for example `popover_spread` as `px(-4.)` and `px(-8.)`). `radius.full` is 999, not the Kit's `9999`.
  - The size tier table (button height, input height and so on) is decided by the Kit's `Size`, and this package does not duplicate those values; `space.control_height` and `space.row_height` equal the default tier heights (24, 32).
  - Static values must not use runtime initialization other than `LazyLock`; `px` and struct literals are constant expressions, so write `static` directly.
  - Logging: none, static data. i18n: style display names are localized by `ui`, keys in [§7](#ui-localization-handoff); this package holds no names.
- **Tests** (`tests/style.rs`, using only the public `theme::` path)

  | Test name | Assertions |
  |---|---|
  | `style_tokens_match_spec_tables` | `insta::assert_snapshot!` on `format!("Precision\n{:#?}\nTactile\n{:#?}", ...)`. Review it to match the spec's value tables item by item. |
  | `default_size_matches_control_height` | Precision: `default_size == Size::Small`, `space.control_height == space.row_height == px(24.)`; Tactile: `Size::Medium`, `px(32.)`. |

- **Completion criteria**　`cargo test -p theme --test integration style::` reports 2 passed, 0 failed, with snapshots reviewed and committed; `cargo build -p theme` exits 0.

### T4 Built-in palettes

- **Purpose**　Enter the Light and Dark semantic colors of Graphite, Paper and Tide and pin the one-to-one mapping between token names and fields, so that external palette parsing, contrast checks and tests all work from the same name table.
- **Prerequisites**　T1's color structures plus `ColorPalette` and `PaletteId`.
- **Files**　Modify `library/theme/src/palette.rs` (append after T1's definitions); `insta` generates the `builtin_palette_values` snapshots under `library/theme/src/snapshots/` (the file name is whatever `insta` outputs, of the form `theme__palette__tests__builtin_palette_values.snap`).
- **Interfaces** (all crate-internal items)

  | Item | Signature | Behavior |
  |---|---|---|
  | Token order | `pub(crate) const COLOR_TOKEN_NAMES: [&str; 30]` | In the row order of the spec's semantic color table: `surface/canvas`, `surface/panel`, `surface/sunken`, `surface/raised`, `surface/node`, `surface/scrim`, `text/primary`, `text/secondary`, `text/muted`, `text/on_accent`, `border/default`, `border/subtle`, `border/focus`, `accent/default`, `accent/hover`, `accent/subtle`, `accent/text`, `state/hover`, `state/pressed`, `state/selected`, `status/success`, `status/warning`, `status/danger`, `status/info`, `canvas/grid`, `canvas/edge`, `canvas/edge_active`, `canvas/port`, `effect/shadow`, `effect/highlight`. |
  | Construct from array | `pub(crate) fn from_values(values: [Hsla; 30]) -> ColorTokens` (`impl ColorTokens`) | Writes `values[i]` into the field for `COLOR_TOKEN_NAMES[i]`. Destructure the array as `let [canvas, panel, ...] = values;` rather than indexing. |
  | Look up by name | `pub(crate) fn token(&self, name: &str) -> Option<Hsla>` (`impl ColorTokens`) | Returns the corresponding field when the name is in the table, otherwise `None`. Use an exhaustive string `match`. |
  | Built-in ids | `pub(crate) const BUILTIN_PALETTE_IDS: [&str; 3]` | `graphite`, `paper`, `tide`. |
  | Built-in palettes | `pub(crate) fn builtin_palettes() -> [ColorPalette; 3]` | In the order of `BUILTIN_PALETTE_IDS`, with `name` as `Graphite`, `Paper` and `Tide`. |
  | Graphite | `pub(crate) fn graphite() -> ColorPalette` | For T8 to fall back on when a lookup fails, identical to `builtin_palettes()[0]`. |

- **Steps**
  1. Write `COLOR_TOKEN_NAMES`, `from_values` and `token`.
  2. Write one module-private `const [u32; 30]` per each of the six palette modes, with elements `0xRRGGBBAA` taken from the three tables in [spec › semantic colors](../../architecture/modules/theme.md#semantic-colors), in token order.
  3. Write a private function that converts `[u32; 30]` through `gpui_kit::rgba(value).into()` to `[Hsla; 30]` and calls `from_values`, plus `graphite()` and `builtin_palettes()`.
  4. Write the unit tests below, run them to generate snapshots, and review line by line against the spec's three tables before committing.
- **Caveats and pitfalls**
  - The spec writes opaque colors with 6 digits (such as `#F3F3F3`), which must be padded with `FF` when entered (`0xF3F3F3FF`); only values with 8 digits (such as `#00000052`) are entered as-is. `gpui_kit::rgba` reads `0xRRGGBBAA` and `gpui_kit::rgb` reads `0xRRGGBB`; use `rgba` only.
  - Built-in palettes do not go through the external parser, avoiding an `unwrap` needed for runtime parse failures.
  - Logging: none, static data. i18n: built-in palette display names are localized by `ui` (keys in [§7](#ui-localization-handoff)); the `name` field is only the display name source for external palettes.
- **Tests** (`#[cfg(test)] mod tests` at the end of `palette.rs`)

  | Test name | Assertions |
  |---|---|
  | `token_names_map_to_distinct_fields` | The name table has 30 distinct items; construct 30 distinct colors and pass them to `from_values`, and `token(COLOR_TOKEN_NAMES[i])` equals the `i`-th color in order; `token("surface/unknown")` is `None`. |
  | `builtin_palettes_define_every_token` | The three palettes' ids, `name`s and order are as above; every token name in all six modes returns `Some` from `token`, and every palette has 30 tokens. |
  | `dark_surfaces_are_never_pure_black` | In the three Dark modes every `surface/*` except `surface/scrim` is not `#000000`; `surface/canvas` is `#161616`, `#1B1815` and `#0E1320` respectively. |
  | `builtin_palette_values` | Write a rounding hex formatting closure in the test, generate 180 lines of `<id> <light\|dark> <token name> <hex>` text, and use `insta::assert_snapshot!`. |

- **Completion criteria**　`cargo test -p theme --lib palette::tests` reports 4 passed, 0 failed, with snapshots reviewed and committed; `cargo build -p theme` exits 0 (the `dead_code` warnings described in §3 are allowed).

### T5 Contrast checks

- **Purpose**　Turn the spec's contrast rule table into one function that built-in palette tests, accent override tests and external palette rejection all call, guaranteeing the same conclusions in all three places.
- **Prerequisites**　T1's `ContrastFailure` and `ResolvedMode`; T2's `contrast_ratio`; T4's `ColorTokens::token` and the built-in palettes (for tests).
- **Files**　Modify `library/theme/src/contrast.rs` (append after T1's definitions).
- **Interfaces** (crate-internal items)

  ```rust
  pub(crate) struct ContrastRule {
      pub(crate) foregrounds: &'static [&'static str],
      pub(crate) backgrounds: &'static [&'static str],
      pub(crate) minimum: f32,
  }

  pub(crate) const CONTRAST_RULES: [ContrastRule; 5];

  pub(crate) fn contrast_failures(tokens: &ColorTokens, mode: ResolvedMode) -> Vec<ContrastFailure>;
  ```

  `CONTRAST_RULES` follows the five-row order of the spec's table: ① foregrounds `text/primary`, `text/secondary`, `text/muted`, `accent/text`, `status/success`, `status/warning`, `status/danger`, `status/info` against backgrounds `surface/panel`, `surface/canvas`, `surface/node`, `surface/raised`, `surface/sunken`, minimum 4.5; ② `text/on_accent` against `accent/default`, `accent/hover`, 4.5; ③ `canvas/edge`, `canvas/edge_active` against `surface/canvas`, 3; ④ `canvas/port` against `surface/node`, 3; ⑤ `border/focus` against `surface/panel`, `surface/sunken`, 3.

  `contrast_failures` iterates in rule order, then foreground order, then background order, appending `ContrastFailure { mode, foreground, background, ratio, minimum }` when `ratio < minimum`, with `foreground` and `background` taken from the rule table's `&'static str`. A pair whose name cannot be resolved is skipped (this only happens when the name table and rule table disagree, and tests guarantee it does not). Callers: T7 tests and T8's `load_palette`.

- **Steps**
  1. Write `ContrastRule`, `CONTRAST_RULES` and `contrast_failures`.
  2. Write the unit tests below.
- **Caveats and pitfalls**
  - Compositing translucent foregrounds and handling translucent backgrounds happen inside T2's `contrast_ratio`; do not composite again here.
  - Compare with `ratio < minimum` and add no tolerance; the smallest margin among built-in palettes is 3.01 for Tide Light `canvas/edge`.
  - Logging: none. External palette rejections are logged once by T8. i18n: none, `ContrastFailure` display is done by `ui` with the `theme.palette_error.contrast_item` key (see [§7](#ui-localization-handoff)).
- **Tests** (`#[cfg(test)] mod tests` at the end of `contrast.rs`)

  | Test name | Assertions |
  |---|---|
  | `rule_names_exist_in_token_table` | Every name in the rule table is in `COLOR_TOKEN_NAMES`. |
  | `builtin_palettes_pass_contrast_rules` | `contrast_failures` returns empty for the Light and Dark of all three palettes. |
  | `builtin_key_ratios_match_spec` | All 24 values in the [spec › contrast](../../architecture/modules/theme.md#contrast) table match one by one (compared after rounding to two decimals): `text/primary` against `surface/panel`; `text/muted` against the minimum of the five surfaces; `text/on_accent` against `accent/default`; `canvas/edge` against `surface/canvas`. |
  | `failures_list_every_failing_pair` | Take Graphite Light and change `text.muted` to `#FFFFFF`: the result has exactly 5 items, all with foreground `text/muted`, backgrounds being the five surfaces of rule ① in order, `minimum` 4.5 and `mode` `Light`. Also change `text.primary` to `#1A1A1A40` (25% opaque) and check the result includes failures for foreground `text/primary`. |

- **Completion criteria**　`cargo test -p theme --lib contrast::tests` reports 4 passed, 0 failed; `cargo build -p theme` exits 0 (the `dead_code` warnings described in §3 are allowed).

### T6 Light/dark modes and preferences

- **Purpose**　Provide `AppearanceMode::resolve` and a serializable `ThemePreference` so that `ui` can save preferences, read preferences written by older versions, and get the same `Dark` as the old version when the system appearance is unknown.
- **Prerequisites**　T1's `AppearanceMode`, `ResolvedMode`, `StyleTheme` and `PaletteId`; T2's `accent_hex`.
- **Files**　Modify `library/theme/src/appearance.rs` (append after T1's definitions); create `library/theme/tests/preference.rs`; `insta` generates `library/theme/tests/snapshots/preference__preference_defaults_match_legacy.snap`.
- **Interfaces**

  ```rust
  impl AppearanceMode {
      pub fn resolve(self, system: Option<ResolvedMode>) -> ResolvedMode;
  }

  #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
  #[serde(default)]
  #[non_exhaustive]
  pub struct ThemePreference {
      pub style: StyleTheme,
      pub palette: PaletteId,
      pub appearance: AppearanceMode,
      #[serde(with = "crate::color::accent_hex")]
      pub accent_override: Option<Rgba>,
  }
  ```

  `resolve`: `Light` returns `Light`, `Dark` returns `Dark`, `System` returns `system`, and returns `Dark` when `system` is `None`. Callers: T8, `ui`.

  `ThemePreference` adds only the `Default` derive relative to the spec: `#[serde(default)]` needs it, and each field defaults to the spec's "`Precision`, `graphite`, `Dark`, no override". Field names are the JSON keys (`style`, `palette`, `appearance`, `accent_override`), enum values are `snake_case` strings, and `PaletteId` is a string. Unknown fields are ignored (no `deny_unknown_fields`). `Rgba` is imported from `gpui_kit::Rgba`.

- **Steps**
  1. Use `git show master:apps/web/src/stores/settings.ts` to read `defaultUiSettings` and `uiSettings` (around lines 49–58), and `git show master:apps/web/src/lib/appearance.ts` to read `registerAppearance`, confirming that the old default is `dark` and `system` follows the system appearance. Reading the old keys `ui.theme` and `ui.primaryColor` and falling back on invalid values is implemented by `ui`; this package only guarantees matching defaults.
  2. Write `AppearanceMode::resolve` and `ThemePreference` in `appearance.rs`.
  3. Create `tests/preference.rs`, write the tests below, run them to generate snapshots and review them.
- **Caveats and pitfalls**
  - `#[non_exhaustive]` prevents other crates from constructing `ThemePreference` with struct literals; tests and `ui` use `ThemePreference::default()` and then assign fields.
  - An invalid `accent_override` string falls back to `None` (T2's adapter handles it), and the other fields are read as usual. `ResolvedMode` has no serde and is not persisted.
  - `ResolvedMode` has no serde and is not persisted.
  - Logging: none, pure functions and serde; deserialization failures are handled and logged by `ui`. i18n: display names for styles, palettes and appearance modes are localized by `ui`, keys in [§7](#ui-localization-handoff).
- **Tests** (`tests/preference.rs`)

  | Test name | Assertions |
  |---|---|
  | `appearance_resolves_system_and_fixed_modes` | `System` + `Some(Light)` → `Light`; `System` + `Some(Dark)` → `Dark`; `System` + `None` → `Dark`; `Light` + `Some(Dark)` → `Light`; `Dark` + `Some(Light)` → `Dark`. |
  | `preference_defaults_match_legacy` | `ThemePreference::default()` is `Precision`, `graphite`, `Dark`, `None`; `serde_json::to_string_pretty` output goes through `insta::assert_snapshot!`, with four keys and `accent_override` as `null`. |
  | `preference_reads_empty_partial_and_unknown_fields` | `{}` reads the defaults; `{"appearance":"light"}` changes only `appearance`; `{"style":"tactile","palette":"tide","future_key":{"nested":1}}` reads `Tactile` and `tide` with the rest defaulted. |
  | `accent_override_round_trips_as_rrggbb` | `{"accent_override":"#409EFF"}` reads as `Some` and serializes to `"accent_override": "#409eff"`; `"#409eff80"` and `"#fff"` read as `None`; `null` reads as `None`. |
  | `resolved_mode_displays_lowercase` | `ResolvedMode::Light.to_string()` is `light` and `Dark` is `dark`. |

- **Completion criteria**　`cargo test -p theme --test integration preference::` reports 5 passed, 0 failed, with snapshots reviewed and committed; `cargo build -p theme` exits 0.

### T7 Theme composition

- **Purpose**　Compose an immutable `AppTheme` from the style, palette, mode and optional accent color, and provide the shadows of every elevation and the top inset highlight; this is the only entry point where `ui` and control packages read appearance.
- **Prerequisites**　T2's `mix_srgb`, `raise_contrast`, `contrast_ratio` and `hex_string`; T3's `for_style`; T4's built-in palettes; T5's `contrast_failures` (for tests).
- **Files**　Modify `library/theme/src/app_theme.rs` (append after T1's definitions); `insta` generates the `shadows_follow_style_and_palette` and `override_contrast_report` snapshots under `library/theme/src/snapshots/`.
- **Interfaces**

  ```rust
  impl AppTheme {
      pub fn resolve(style: StyleTheme, palette: &ColorPalette, mode: ResolvedMode, accent_override: Option<Rgba>) -> AppTheme;
      pub fn shadow(&self, elevation: Elevation) -> Vec<BoxShadow>;
      pub fn top_highlight(&self) -> Option<BoxShadow>;
  }
  ```

  `resolve`:
  1. `colors` takes a clone of `palette.light` or `palette.dark`, `style` takes a clone of `StyleTokens::for_style(style)`, `style_theme` takes the parameter, the `palette` field takes a clone of `palette.id`, and `mode` takes the parameter.
  2. When `accent_override` is `Some(c)`, first set `c`'s alpha to 1, then rewrite per [spec › accent override](../../architecture/modules/theme.md#accent-override): `accent.default` is `c`; `accent.hover` is `mix_srgb(c, black, 0.8)` (Light) or `mix_srgb(c, white, 0.8)` (Dark); `accent.subtle` is `c` with alpha 0.10 (Light) or 0.16 (Dark); `state.selected` is `c` with the alpha of the palette's original `state.selected`; `accent.text` is `raise_contrast(c, the five surfaces, 4.5, mode)`, where the five surfaces are `surface.panel`, `surface.canvas`, `surface.node`, `surface.raised` and `surface.sunken`; `border.focus` is `raise_contrast(c, [panel, sunken], 3.0, mode)`; `canvas.edge_active` is `raise_contrast(c, [canvas], 3.0, mode)`; `text.on_accent` is the candidate among white, black, `surface.canvas` and `surface.panel` with the highest minimum contrast against `accent.default` and `accent.hover`, with white winning ties.
  3. Emit the log, then return.

  `shadow`: take the blur, vertical offset and spread of that elevation from `style.elevation` (`Node` and `Control` have no spread token, so spread is 0), with horizontal offset always 0, color `colors.effect.shadow` and `inset` `false`. When blur, offset and spread are all 0, do not add this item. Then, if `top_highlight()` is `Some`, append it. Return order: outer shadows first, the inset highlight last.

  `top_highlight`: return `None` when `style.highlight.offset_y` is 0; otherwise return `BoxShadow { color: colors.effect.highlight, offset: point(px(0.), offset_y), blur_radius: px(0.), spread_radius: px(0.), inset: true }`.

  Callers: T8, T9, T10, `ui`, node-graph (`Elevation::Node`).

- **Steps**
  1. Use `git show master:apps/web/src/lib/appearance.ts` to read the `color-mix(in srgb, primary 80%, #000 or #fff)` for `--el-color-primary-dark-2` in `registerAppearance`, confirming the hover color mix direction: light colors mix with black, dark colors with white. Keep that mix; discard Element Plus's `light-1…9` scales and host messages.
  2. Write `resolve` (without override), `shadow` and `top_highlight`.
  3. Write the accent override.
  4. Write the logging and the unit tests below, run them to generate snapshots and review them.
- **Caveats and pitfalls**
  - `BoxShadow`, `point`, `px`, `Rgba` and `Hsla` are imported from `gpui_kit`. `BoxShadow` fields are all public, so write struct literals directly.
  - `resolve` allocates no large objects: it only clones the two token structures and the id string; `raise_contrast` takes at most 100 steps. The spec requires under 50µs per call.
  - "`popover` additionally gets a background blur" in the spec's naming table is not a `BoxShadow`, and `shadow` does not return it; the caller reads `style.material.backdrop_blur` for the floating-layer backdrop blur and, when the GPU does not support it, falls back to an opaque surface per the spec.
  - The overridden result must satisfy the whole contrast table: when `accent/text`, `border/focus` or `canvas/edge_active` fall short they are adjusted by `raise_contrast`, and `text/on_accent` is chosen among candidates. `accent/default` keeps the original override color.
  - When `state.selected` follows the override color, keep the palette's original alpha; this is the implementation reading of the spec's "follows the override color likewise".
  - Logging: at the end of `resolve` emit `tracing::debug!(style = ?style_theme, palette = %palette.id.0, mode = %mode, accent_override = accent_override.is_some(), "theme resolved")`. Open no span: resolution is a short synchronous operation and reuses the caller's span. Do not log color values. i18n: none, this task has no user-visible text.
- **Tests** (`#[cfg(test)] mod tests` at the end of `app_theme.rs`, using `crate::palette::builtin_palettes()` and `crate::color::hex_string`)

  | Test name | Assertions |
  |---|---|
  | `resolve_copies_tokens_without_override` | Graphite, Dark, Precision, no override: `colors == palette.dark`, `style == *for_style(Precision)`, and `style_theme`, `palette` and `mode` are correct. |
  | `resolve_uses_style_parameter` | `Tactile` gives Tactile tokens and `Tactile`; `Precision` gives Precision tokens and `Precision`. |
  | `accent_override_derives_family` | Override `#409eff`, Graphite Light: `accent.default` is `#409eff`, `accent.hover` is `#337ecc`, `accent.subtle` is `#409eff1a`, `state.selected` is `#409eff1f`, `text.on_accent` is `#000000`. Graphite Dark: `accent.hover` is `#66b1ff`, `accent.subtle` is `#409eff29`, `state.selected` is `#409eff33`, `text.on_accent` is `#000000`. |
  | `accent_text_meets_contrast_on_every_surface` | Overrides `#409eff`, `#ffff00`, `#000080` × three palettes × two modes: `accent.text`'s `contrast_ratio` against the five surfaces is at least 4.5. |
  | `override_contrast_report` | The same 18 combinations give an empty `contrast_failures` result; output the hexadecimal values of each combination's `accent.text`, `border.focus`, `canvas.edge_active` and `text.on_accent` line by line as `<override> <palette> <mode> ...` and use `insta::assert_snapshot!`. |
  | `shadows_follow_style_and_palette` | Under Graphite Dark, format both styles × four elevations' `shadow` and `top_highlight` item by item (colors with `hex_string`, geometry as pixel values) and snapshot them; also assert that Precision's `Panel`, `Node` and `Control` are empty and `Popover` has exactly 1 item (offset 4, blur 16, spread -4), and that Tactile's four elevations all have 2 items with the second item's `inset` true. |
  | `top_highlight_absent_when_offset_zero` | Precision is `None`; Tactile is `Some`, with `inset` true, vertical offset 1, and color equal to `colors.effect.highlight`. |
  | `resolve_stays_within_budget` | `#[ignore = "timing check, run with --release"]`. Resolve Graphite Light with override `#ffff00` 10 000 times in a row, with an average under 50µs. |

- **Completion criteria**　`cargo test -p theme --lib app_theme::tests` reports 7 passed, 1 ignored, 0 failed, with snapshots reviewed and committed; `cargo test -p theme --release --lib app_theme::tests::resolve_stays_within_budget -- --ignored` reports 1 passed; `cargo build -p theme` exits 0.

### T8 Registry and external palettes

- **Purpose**　Hold built-in and external palettes, load external palettes per the contract and reject unreadable ones, and resolve a preference into an `AppTheme` without ever failing; this is the only resolution entry point `ui` needs to call.
- **Prerequisites**　T4's name table, built-in palettes and `graphite()`; T5's `contrast_failures`; T6's `ThemePreference` and `AppearanceMode::resolve`; T7's `AppTheme::resolve`; T2's `parse_hex_color`.
- **Files**　Modify `library/theme/src/registry.rs` (append after T1's definitions); create `library/theme/tests/registry.rs`, `library/theme/tests/fixtures/palette.json` and `library/theme/tests/fixtures/palette.toml`.
- **Interfaces**

  ```rust
  pub struct ThemeRegistry { palettes: Vec<ColorPalette> }

  impl ThemeRegistry {
      pub fn with_builtins() -> ThemeRegistry;
      pub fn load_palette(&mut self, source: &str, format: PaletteFormat) -> Result<PaletteId, PaletteError>;
      pub fn palette(&self, id: &PaletteId) -> Option<&ColorPalette>;
      pub fn palettes(&self) -> impl Iterator<Item = &ColorPalette>;
      pub fn resolve(&self, preference: &ThemePreference, system: Option<ResolvedMode>) -> AppTheme;
  }
  ```

  | Method | Behavior |
  |---|---|
  | `with_builtins` | `palettes` are the three items of `builtin_palettes()`, in the order graphite, paper, tide. |
  | `load_palette` | Check in the following order and return on the first failure: ① `source.len() > 65_536` → `TooLarge`; ② read into the private structure `PaletteSource` with `serde_json::from_str` or `toml::from_str` per `format`, failure → `Parse`; ③ `id` equals one of `BUILTIN_PALETTE_IDS` → `ReservedId`; ④ for `Light` and then `Dark`, check every token name in token order: not in the table → `MissingToken { mode, token }`, value not a string or `parse_hex_color` returns `None` → `InvalidColor { mode, token }`; ⑤ call `contrast_failures` for both modes and concatenate in Light, Dark order, non-empty → `Contrast { failures }`. When all pass, construct the `ColorPalette`: when an external palette with the same id exists, replace it in place, otherwise append it at the end; return the `PaletteId`. On failure the registry is unchanged. |
  | `palette` | Look up by id. |
  | `palettes` | `self.palettes.iter()`: built-ins first, external palettes in first-load order. |
  | `resolve` | `mode = preference.appearance.resolve(system)`; look up the palette by `preference.palette`, and when it is not found log `warn` and use `graphite`; `AppTheme::resolve(preference.style, palette, mode, preference.accent_override)`. |

  Private parsing structures (unknown top-level fields are ignored; unknown keys and values of any type in `light` and `dark` are ignored):

  ```rust
  #[derive(Deserialize)]
  struct PaletteSource {
      id: String,
      name: String,
      light: BTreeMap<String, TokenValue>,
      dark: BTreeMap<String, TokenValue>,
  }

  #[derive(Deserialize)]
  #[serde(untagged)]
  enum TokenValue {
      Text(String),
      Other(IgnoredAny),
  }
  ```

  Also add a crate-internal method `fn reason(&self) -> &'static str` (`impl PaletteError`) with an exhaustive `match` returning `too_large`, `parse`, `missing_token`, `invalid_color`, `reserved_id`, `contrast`, used only for a log field.

- **Steps**
  1. Write `ThemeRegistry`, `with_builtins`, `palette` and `palettes` in `registry.rs`.
  2. Write `PaletteSource`, `TokenValue` and the five-step checks and insertion of `load_palette`.
  3. Write `resolve` and `reason`.
  4. Add the logging below.
  5. Hand-write the two fixtures: `palette.json` uses Graphite's 60 values with `id` `graphite-copy` and `name` `Graphite Copy`, adding `"format_version": 2` and `"author": {"handle": "sample"}` at the top level, and adding `"surface/glass": "#FFFFFF"` and `"future/weight": 3` in `light`; `palette.toml` uses Tide's 60 values with `id` `tide-copy` and `name` `Tide Copy`, adding `format_version = 2` at the top level and `"surface/glass" = "#000000"` in `[dark]`.
  6. Create `tests/registry.rs` and write the tests below.
- **Caveats and pitfalls**
  - The size check comes before parsing, uses the byte length `source.len()`, with a 64 KiB = 65 536-byte limit; a value exactly at the limit loads.
  - TOML keys containing `/` must be quoted: `"surface/canvas" = "#F3F3F3"`.
  - A missing or wrongly typed `id`, `name`, `light` or `dark` counts as `Parse`; a missing token in `light` or `dark` counts as `MissingToken` and is not filled with a default.
  - The `token` of `MissingToken` and `InvalidColor` and the names of `ContrastFailure` are taken from `COLOR_TOKEN_NAMES` or the rule table's `&'static str`; do not borrow from the input.
  - The fallback in `resolve` must not `unwrap`: first look up `PaletteId::default()`, and if it is still not found (which only happens when the registry is corrupted), create one with `graphite()` and borrow it from a local variable.
  - `ThemeRegistry` adds no derives per the contract; the spec requires it to be `Send + Sync`, which `Vec<ColorPalette>` satisfies naturally.
  - External palettes are a new format with no counterpart in `master`; the two fixtures are hand-written per step 5 of this task and contain no user data.
  - Logging (using `tracing` directly, opening no span, reusing the caller's span from `ui`):
    - On `load_palette` failure, log once before returning with `tracing::warn!(palette_id = %id, reason = error.reason(), failures, "palette rejected")`. `id` only has a value after step ② succeeds, so use a separate `warn!` without a `palette_id` field for `TooLarge` and `Parse`; `failures` is the number of failing items for `Contrast` and 0 for other variants. Do not log the source string, color values or file paths. After `ui` receives the error it only localizes and displays it and does not log it again at `warn` or above.
    - On `load_palette` success, log `tracing::debug!(palette_id = %id, replaced, "palette loaded")`, where `replaced` indicates whether an external palette with the same id was replaced.
    - On a `resolve` fallback, log `tracing::warn!(palette_id = %preference.palette.0, fallback = "graphite", "palette not registered")`.
  - i18n: the six `PaletteError` variants are mapped by `ui` to `theme.palette_error.*` keys, and each `ContrastFailure` of `Contrast` is displayed with `theme.palette_error.contrast_item`, see [§7](#ui-localization-handoff).
- **Tests** (`tests/registry.rs`; fixtures are read with `include_str!("fixtures/palette.json")`, and variants are produced by first parsing with `serde_json::from_str::<serde_json::Value>` and then modifying and serializing in the test, or by string replacement on the TOML text)

  | Test name | Assertions |
  |---|---|
  | `builtins_are_listed_in_order` | `palettes()`'s ids are graphite, paper, tide in order, and `palette(&PaletteId("paper".into()))` is `Some`. |
  | `valid_json_and_toml_palettes_load` | The two fixtures load successfully as `Json` and `Toml`, returning `graphite-copy` and `tide-copy`, with `palettes()` having 5 items, `name` matching the fixture values, and `graphite-copy`'s `light` equal to built-in Graphite's `light`. |
  | `unknown_fields_are_ignored` | Unknown top-level fields, unknown token keys and unknown non-string values in the fixtures do not affect loading (covered by the previous test's fixtures; this test additionally adds `"future/list": [1, 2]` to the JSON `dark` and still loads successfully). |
  | `oversized_source_is_rejected` | Padding the JSON fixture with spaces to 65 537 bytes → `TooLarge`; padding to exactly 65 536 bytes → loads successfully. |
  | `malformed_source_is_rejected` | `"{"` as `Json` → `Parse`; `"id ="` as `Toml` → `Parse`; JSON with `name` removed → `Parse`. |
  | `missing_token_names_mode_and_token` | Removing `text/muted` from `dark` → `MissingToken { mode: Dark, token: "text/muted" }`. |
  | `invalid_color_names_mode_and_token` | Changing `light`'s `accent/default` to `"#fff"` → `InvalidColor { mode: Light, token: "accent/default" }`; changing it to the number `12` → the same variant. |
  | `builtin_ids_are_reserved` | Changing `id` to `paper` → `ReservedId`, and `palettes()` still has 3 items. |
  | `low_contrast_palette_is_rejected` | Changing `dark`'s `text/muted` to `#333333` → `Contrast`, with non-empty `failures` where every item has `mode` `Dark` and `foreground` `text/muted`; `palette` cannot find that id. |
  | `later_external_palette_replaces_earlier` | Load two JSON files with the same id but different `name`s one after the other: `palettes()` has 4 items and the 4th item's `name` is the latter. |
  | `resolve_falls_back_to_graphite` | The preference's palette is `missing`: the result's `palette` is `graphite` and `colors` equals Graphite Dark. |
  | `resolve_uses_preference_and_system_mode` | Preference `Tactile`, `tide`, `System`: when `system` is `Some(Light)`, `mode` is `Light`, `style_theme` is `Tactile` and `palette` is `tide`; when `system` is `None`, `mode` is `Dark`. |
  | `public_types_are_send_sync` | A test `fn assert_send_sync<T: Send + Sync + 'static>() {}` called on `AppTheme`, `ColorPalette`, `ThemeRegistry`, `ThemePreference`, `StyleTokens` and `PaletteError`. |

  `PaletteError` is `#[non_exhaustive]`, and tests use forms such as `assert!(matches!(result, Err(PaletteError::MissingToken { mode: ResolvedMode::Dark, token: "text/muted" })))`.

- **Completion criteria**　`cargo test -p theme --test integration registry::` reports 13 passed, 0 failed; `cargo build -p theme` exits 0 with no warnings.

### T9 Kit projection tests and call order

- **Purpose**　Prove that after `apply_to_kit` the colors read by Kit components and the Base layer (scrollbars, drag handles) match `AppTheme`, and pin the two-step call order `ui` must follow; with the wrong order, switching light/dark lets the Kit override this package's colors with its own palette.
- **Prerequisites**　T1's `apply_to_kit`; T4's built-in palettes; T7's `AppTheme::resolve`.
- **Files**　Modify `library/theme/src/kit.rs` (append `#[cfg(test)] mod tests` after `apply_to_kit`).
- **Interfaces**　No new public items. T1 already provides `theme::install`, which pins the following order:

  1. `cx.set_global(app_theme.clone())`;
  2. `gpui_kit::component::Theme::change(kit_mode, None, cx)`, with `kit_mode` mapped from `app_theme.mode`;
  3. `gpui_kit::component::Theme::update(cx, |kit| apply_to_kit(&app_theme, kit))`.

  `gpui_kit::init(cx)` must already have been called once before step 2. `ui` and the example call only `install` and do not split the three steps themselves.

- **Steps**
  1. Read the source notes for `Theme::update`, `Theme::edit`, `Theme::change` and `Theme::sync_base` in `gpui-component-0.12.0/src/theme/mod.rs` (Kit source can be found under `~/.cargo/registry/src/*/gpui-component-0.12.0/`).
  2. Write the tests below in `kit.rs`.
- **Caveats and pitfalls**
  - `install` calls `Theme::change` before `Theme::update`. After the closure returns, `Theme::edit` reloads the registered Kit configuration for that mode if it finds `mode` changed, overwriting colors written by the closure; the wrapper keeps callers from missing the order.
  - The projection target is `gpui_kit::component::Theme`. Do not write `gpui_kit::base::Theme` directly: `Theme::update` calls `sync_base` on completion to rebuild the Base layer copy from the Kit theme. Do not bypass `update` with `Theme::global_mut`, or the Base layer and `tokens` will not be synchronized.
  - `gpui_kit::component::Theme` contains `Rc` and is not `Send`; it is used only on the UI thread, and `AppTheme` does not hold it.
  - Tests use `#[gpui_kit::test]` and `gpui_kit::TestAppContext`. With `test-support` enabled, `gpui_kit::*` exports GPUI's `test` macro, which shadows Rust's `#[test]`, so the test module imports the needed types by name and does not write `use gpui_kit::*`. If macro expansion reports that `gpui` cannot be found, add `extern crate gpui_kit as gpui;` inside the test module (the Kit's `lib.rs` documents this alias usage).
  - Tests call `gpui_kit::init(cx)` first inside `cx.update(|cx| { ... })`.
  - Logging: none, `apply_to_kit` is a synchronous assignment with no failure path. i18n: none.
- **Tests** (`#[cfg(test)] mod tests` in `kit.rs`)

  | Test name | Assertions |
  |---|---|
  | `kit_fields_follow_app_theme` | For the two themes Graphite Light Precision and Tide Dark Tactile, after calling `install`: `Theme::global(cx)`'s `mode`, `background`, `popover`, `foreground`, `muted`, `border`, `primary`, `danger`, `primary_foreground`, `primary_hover`, `selection`, `link`, `list_hover`, `table_row_border`, `radius`, `radius_lg` and `font_size` equal their mapping sources; `gpui_kit::base::Theme::global(cx)`'s `appearance` matches the mode, `tokens.colors.primary` equals `accent.default`, and `tokens.radius.md` equals `style.radius.md`. |
  | `kit_projection_survives_mode_switch` | `install` Graphite Light first, then `install` Graphite Dark: the Kit's `background` equals Graphite Dark's `surface.canvas` and `mode` is `ThemeMode::Dark`. |

- **Completion criteria**　`cargo test -p theme --lib kit::tests` reports 2 passed, 0 failed; `cargo build -p theme` exits 0.

### T10 Example window

- **Purpose**　Provide a manual review entry point independent of `ui` so that design and development can see all combinations of both styles, three palettes, light/dark and follow-system in one window, and demonstrate the correct order for `ui` to mount the theme.
- **Prerequisites**　T8's `ThemeRegistry`; the call order defined by T9; T7's `shadow` and `top_highlight`.
- **Files**　Create `library/theme/examples/gallery.rs`. Cargo discovers examples automatically, so `Cargo.toml` is not modified.
- **Interfaces**　No public items. Run command `cargo run -p theme --example gallery`. The example uses only the public interfaces of `theme` and `gpui_kit` (examples are separate crates and cannot see `pub(crate)` items).
- **Steps**
  1. In `main`, call `gpui_kit::application().run(|cx| { ... })`, first `gpui_kit::init(cx)`, then `gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| cx.new(|cx| Gallery::new(window, cx)))`; `open_window` returns a `Result`, and on failure call `cx.quit()` to exit, without `unwrap` and without printing.
  2. `Gallery` holds a `ThemeRegistry::with_builtins()`, a `ThemePreference`, the system appearance `Option<ResolvedMode>` and an appearance `Subscription`. In `new`, map `window.appearance()` to the system appearance (`Light`, `VibrantLight` → `Light`; `Dark`, `VibrantDark` → `Dark`, with an exhaustive `match`), use `cx.observe_window_appearance(window, ...)` to update and reapply when the system appearance changes, then apply the theme for the first time.
  3. Write `apply(&mut self, cx)`: `registry.resolve(&preference, system)`, call `theme::install(app_theme, cx)` to mount it, `cx.notify()`.
  4. Put three groups of Kit `Button`s in the top toolbar: style (Precision, Tactile), palette (iterating the ids of `registry.palettes()`), appearance (System, Light, Dark), plus a button toggling the accent override (none, `#409eff`). Button size uses `Sizable::with_size(theme.style.default_size)`. Clicking modifies `preference` and then calls `apply`.
  5. Lay out the body with style tokens: the outer container uses `gap(style.space.panel_gap)` and `p(style.space.panel_inset)`; the left panel uses `bg(surface.panel)`, radius `radius.panel`, border width `border.panel_outline`, color `border.default` and `shadow(Elevation::Panel)`, with sample text in `text.primary`, `text.secondary`, `text.muted` and `accent.text` (font sizes `font.size_md`, `font.size_sm`) and four `status/*` color swatches; the right side is the canvas area, `bg(surface.canvas)`, drawing a dot grid with a GPUI `canvas` element at `style.canvas.grid_size` spacing (color `canvas.grid`), with two node cards on top (`surface.node`, `border.default`, `radius.md`, `space.node_padding`, `shadow(Elevation::Node)`) and a floating card (`surface.raised`, `radius.lg`, `shadow(Elevation::Popover)`).
  6. Put 30 token swatches at the bottom, labeled with token names and listing fields one by one (examples cannot see `COLOR_TOKEN_NAMES`).
  7. Run the build command in the completion criteria and review the combinations below manually on this machine.
- **Caveats and pitfalls**
  - Read `.agents/skills/gpui-kit` and `.agents/skills/gpui-kit-design-guides` first, and check the exact signatures of `Button`, `Sizable`, `canvas`, `paint_quad`, `fill`, border and radius methods in the pinned source; do not extrapolate from React or older GPUI usage.
  - In the example, all colors, radii, spacing and shadows come from tokens, with no color literals. The dot radius is `style.canvas.grid_dot`; the example draws only the dot grid and no edges.
  - The dot grid computes points per frame from the visible area, and the count grows with window area; do not cache it as an image.
  - Follow-system platform differences: macOS triggers `observe_window_appearance` from the system appearance notification; Windows and Linux depend on the window appearance GPUI provides, and on Linux it depends on whether the desktop environment reports appearance through the portal. GPUI 0.3.15's `Window::appearance` always returns a value, and the example always passes `Some`; `None` (resolved as `Dark`) only occurs when a caller cannot obtain the window appearance, see [§8 item 13](#8-open-questions).
  - The example does not call `ThemeRegistry::load_palette` and does not read files.
  - Logging: none, the example installs no `tracing` subscriber, so library events are not output. i18n: none, the example ships with no application, and buttons and labels are developer-facing English.
- **Tests**　No automated tests. Manual checklist (run everything on macOS; run on Windows and Linux when available and record the platforms):

  | Check | Expectation |
  |---|---|
  | 2 styles × 3 palettes × Light/Dark, 12 combinations in total | After switching each group, the whole window's colors, radii and spacing change together, and Kit buttons match the self-drawn areas. |
  | Precision | Panels sit flush against edges, with no panel shadow and no top inset highlight; only popovers have shadows; control height 24. |
  | Tactile | Panel gap 8, 1 px outline on all sides, soft shadow and top inset highlight; control height 32. |
  | System | Switch light/dark in system settings and the window follows without a restart. |
  | After switching light/dark | Kit buttons' primary color and background do not fall back to the Kit's own palette (verifying T9's order). |
  | Accent override `#409eff` | Primary buttons, focus-related colors and `accent.text` change accordingly. |

- **Completion criteria**　`cargo build -p theme --example gallery` exits 0 with no warnings; `cargo clippy -p theme --all-targets -- --deny warnings` exits 0; the manual checklist results are recorded item by item (including unchecked platforms and the reason).

## 7. Final acceptance

After T10 merges, the module owner runs the following at the repository root:

```sh
cargo build -p theme --locked
cargo test -p theme --locked
cargo clippy -p theme --locked --all-targets -- --deny warnings
cargo fmt --check
cargo build -p theme --locked --example gallery
cargo metadata --locked --format-version 1 --no-deps | jq -r '.packages[] | select(.name == "theme") | .dependencies[] | select(.path != null) | .name'
cargo metadata --locked --format-version 1 | jq -r '[.packages[] | select(.name == "gpui-pre" or .name == "gpui-kit")] | map(.name + " " + .version) | sort | join(",")'
cargo tree -d --workspace -e normal,dev | grep -E '^gpui'
```

Expected:

- The first five exit 0 with no warnings.
- `cargo test -p theme --locked` reports 25 unit tests passed and 1 ignored (T2 8, T4 4, T5 4, T7 7+1, T9 2), 20 integration tests passed (`style` 2, `preference` 5, `registry` 13) and 0 failed.
- The sixth has no output: `theme` has no path dependencies and does not depend on any package under `crates/`, on `types` or on another `library/` package.
- The seventh outputs exactly `gpui-kit 0.12.0,gpui-pre 0.3.15`.
- The eighth has no output (`grep` exit code 1): the workspace resolves only one GPUI.
- Timing: `cargo test -p theme --release --lib app_theme::tests::resolve_stays_within_budget -- --ignored` reports 1 passed.

Completion checklist (from [`../AGENTS.md`](../AGENTS.md#completion-conditions-delivered-in-isolation)):

| Condition | Evidence |
|---|---|
| Contracts match the code | Compare [spec › contracts](../../architecture/modules/theme.md#contracts) item by item with the re-exports of `src/contracts.rs`: type names, fields, derives and signatures match; the only additions relative to the spec are the derives and `Display` listed in the T1 and T6 tables. |
| fmt, Clippy and tests pass | the commands above. |
| Token completeness | T4 `token_names_map_to_distinct_fields`, `builtin_palettes_define_every_token`; T3 `style_tokens_match_spec_tables`. |
| Contrast | T5 `builtin_palettes_pass_contrast_rules`, `builtin_key_ratios_match_spec`; external palettes T8 `low_contrast_palette_is_rejected`. |
| Dark has no pure black | T4 `dark_surfaces_are_never_pure_black`. |
| Accent override | T7 `accent_override_derives_family`, `accent_text_meets_contrast_on_every_surface`, `override_contrast_report`; the derived results of all 18 combinations satisfy the whole table with empty `contrast_failures`. |
| Preference compatibility | T6 `preference_reads_empty_partial_and_unknown_fields`, `accent_override_round_trips_as_rrggbb`; unknown palette fallback T8 `resolve_falls_back_to_graphite`. |
| External palettes | T8's `oversized_source_is_rejected`, `malformed_source_is_rejected`, `missing_token_names_mode_and_token`, `invalid_color_names_mode_and_token`, `builtin_ids_are_reserved`, `low_contrast_palette_is_rejected`, `unknown_fields_are_ignored`. |
| Kit bridge | T9 `kit_fields_follow_app_theme`, `kit_projection_survives_mode_switch`. |
| Design alignment | Not covered: the repository has no exported Figma variable list, see [§8 item 9](#8-open-questions). |
| Old settings mapping | Part of `ui` acceptance; this package guarantees matching defaults with T6 `preference_defaults_match_legacy`. |
| Dependency edges | the two `cargo metadata` checks above. |
| Failure, cancellation and progress paths | six external palette failures (T8), preference read failures (T2, T6), palette fallback (T8). All operations are synchronous and short, with no cancellation or progress. |
| Performance | T7 `resolve_stays_within_budget` (release). |
| Threading | T8 `public_types_are_send_sync`. |

### UI localization handoff

This package produces no copy. The following keys are handed to the `ui` work order for registration (`en` and `zh-CN`), and the old dictionaries are in `master:packages/i18n/src/locales/{en,zhCn}.json`. `ui` maps each `PaletteError` variant to the corresponding key; `{mode}` is filled with the text of the light/dark display name key.

| Key | en | zh-CN | Old key |
|---|---|---|---|
| `settings.theme.appearance` | Appearance mode | 外观模式 | `外观模式` |
| `settings.theme.appearance.system` | Follow system | 跟随系统 | `跟随系统` |
| `settings.theme.appearance.light` | Light | 浅色 | `浅色` |
| `settings.theme.appearance.dark` | Dark | 深色 | `深色` |
| `settings.theme.accent` | Theme color | 主题颜色 | `主题颜色` |
| `settings.theme.style` | Visual style | 视觉风格 | none |
| `settings.theme.style.precision` | Precision | 精密扁平 | none |
| `settings.theme.style.tactile` | Tactile | 轻触觉悬浮 | none |
| `settings.theme.palette` | Color palette | 调色板 | none |
| `settings.theme.palette.graphite` | Graphite | 石墨 | none |
| `settings.theme.palette.paper` | Paper | 纸感 | none |
| `settings.theme.palette.tide` | Tide | 潮汐 | none |
| `theme.palette_error.too_large` | The palette file is larger than 64 KiB. | 调色板文件超过 64 KiB。 | none |
| `theme.palette_error.parse` | The palette file cannot be read. | 无法读取调色板文件。 | none |
| `theme.palette_error.missing_token` | The {mode} palette is missing {token}. | {mode}调色板缺少 {token}。 | none |
| `theme.palette_error.invalid_color` | The {mode} color {token} must be #rrggbb or #rrggbbaa. | {mode}颜色 {token} 必须是 #rrggbb 或 #rrggbbaa。 | none |
| `theme.palette_error.reserved_id` | This palette ID is reserved for a built-in palette. | 该调色板 ID 已被内置调色板占用。 | none |
| `theme.palette_error.contrast` | The palette fails {count} contrast checks. | 调色板有 {count} 项对比度检查未通过。 | none |
| `theme.palette_error.contrast_item` | {mode}: {foreground} on {background} is {ratio}, needs {minimum}. | {mode}：{foreground} 在 {background} 上为 {ratio}，至少需要 {minimum}。 | none |

## 8. Open questions

1. **Rule values without tokens.** The focus ring's 2px offset 1px and 3px offset 2px, the disabled opacity 0.45, the pressed displacement 0.5px and the floating-layer opacity 0.92 in the control states and rules comparison have no `StyleTokens` field. `ui` needs the focus ring and disabled values. It must be decided whether to add them to the contract as new tokens (tokens are only added, never removed).
2. **Design alignment tests lack input.** The spec requires CI to compare against "the variable list exported in the repository", but that file does not exist in the repository, and neither its format nor its exporter is agreed. Until that file exists, this work order does not implement design alignment tests.
3. **Contrast of translucent backgrounds.** The spec only specifies that translucent foregrounds are composited first. An external palette's `surface/*` or `accent/default` may carry transparency; T2 takes the lower of "composited onto pure white" and "composited onto pure black" for translucent backgrounds. Keep that algorithm; tokens are not required to be opaque, to avoid rejecting translucent surfaces their authors designed deliberately.
4. **Allowed values of an external palette `id`.** The spec only forbids duplicate built-in names and does not restrict the empty string, length or character set. T8 accepts any string.
5. **Where `System` "cannot be obtained" comes from.** GPUI 0.3.15's `App::window_appearance` and `Window::appearance` both return a non-optional `WindowAppearance`, so "the system did not report" cannot be distinguished. When `ui` passes `None` must be decided in the `ui` work order.

The spec's existing "external palette location and discovery" and "font size and `fontScale`" items do not affect this package's implementation and are still tracked in [spec › open questions](../../architecture/modules/theme.md#open-questions).
