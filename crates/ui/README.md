# `ui`

Desktop UI crate for Openflow built with GPUI and GPUI Kit.

## UI Snapshot Capture

`ui_snapshot` renders every Openflow route inside a GPUI window of a fixed size (1280×800 unless `--size` says otherwise) using an isolated temporary data directory and saves deterministic PNG screenshots for visual review and regression checks. It never reads or modifies real user data.

The tool runs the real app state inside GPUI's `HeadlessAppContext`: text is shaped by the platform text system and frames are rendered off screen (Metal on macOS, wgpu on Linux), so it needs neither a display server nor screen-recording permission. It works on macOS and Linux; on Linux without a GPU, Mesa's lavapipe software Vulkan driver is enough. Windows is not supported yet because GPUI has no headless renderer there. Install CJK fonts (for example `fonts-noto-cjk`) on Linux, or `zh-CN` captures show missing glyphs.

### Usage

```sh
cargo run -p ui --example ui_snapshot -- --out /path/to/snapshots
```

### Flags

- `--out <dir>` (required): destination root directory for captured PNGs.
- `--routes <list|all|none>` (optional): comma-separated route slugs to capture (for example `home,projects,workspace,settings-text-models`, or `settings` for all settings sections). Defaults to all routes: `welcome`, `home`, `projects`, `assets`, `plugins`, `plugins-installed`, `workspace`, `document`, `document-reference-picker`, every `settings-<section>` route, `settings-plugins-installed`, `settings-plugin-example`, `settings-developer-unlocked`, `settings-logs-seeded`, `design-gallery`, `design-gallery-2`, `design-gallery-tactile` and `design-gallery-tactile-2`. The group slugs `design-gallery` and `design-gallery-tactile` expand to both pages of their style. The `semantic-*`, `canvas-arrange-spine*`, `assistant-panel`, `assistant-history`, `assistant-references`, `assistant-patch-approval`, `assistant-plugin-commands`, `assistant-plugin-processing`, `assistant-plugin-transcript`, `templates-tab-preview`, `assemble-film`, `assemble-film-ready`, `home-activity`, `settings-plugin-busy`, `settings-plugin-assistant` and `settings-plugins-assistant-order` routes, and the `assistant-plugin-tool-approval` overlay, are opt-in and are not part of the default set.
- `--overlays <list|all|none>` (optional): comma-separated overlay slugs to capture (see [Overlays](#overlays)). Defaults to all overlays except the opt-in `plugin-contribution-confirm`, `plugin-install-assistant` and `assistant-plugin-tool-approval` overlays.
- `--modes <list>` (optional): comma-separated appearance modes (`light`, `dark`). Defaults to `light,dark`.
- `--locale <en|zh-CN>` (optional): interface locale. Defaults to `zh-CN`.
- `--size <WIDTHxHEIGHT>` (optional): logical window size. Defaults to `1280x800`; sizes below the app's 960×700 minimum window are rejected. The documented presets are `960x700` (compact), `1280x800` (default), `1920x1080` (full HD) and `2560x1080` (ultrawide); larger sizes are allowed. The size is not part of the output path, so give each size its own `--out` directory.
- `--palette <graphite|paper|tide>` (optional): palette installed in the snapshot app for every capture. Defaults to the palette in the seeded app settings (`graphite`). Accepts one value per invocation.
- `--style <precision|tactile>` (optional): style installed in the snapshot app for every route and overlay capture. Defaults to the style in the seeded app settings (`precision`). Accepts one value per invocation. Design-gallery captures keep their own style per page.

Capturing one overlay in isolation:

```sh
cargo run -p ui --example ui_snapshot -- \
  --routes none --overlays new-project,canvas-context-menu --modes light --locale en \
  --out /tmp/snapshots
```

### Theme Regression Captures

The palette and style flags override the theme that `UiPreferences::set_theme_preference` installs, and the run verifies the installed `AppTheme` before capturing. Capture every palette, style and appearance combination into separate output directories:

```sh
for palette in graphite paper tide; do
  for style in precision tactile; do
    cargo run -p ui --example ui_snapshot -- \
      --routes home,welcome,projects --overlays none \
      --palette "$palette" --style "$style" \
      --out "/tmp/snapshots/$palette-$style"
  done
done
```

Each invocation writes its own `<out>/<locale>/<mode>/home.png`, `welcome.png` and `projects.png`; the theme is not part of the output path.

Gallery captures install their page's style, so after the gallery loop the run restores the pre-gallery style, reapplies the requested mode and palette, and verifies the installed `AppTheme`. To check that a gallery page's style does not leak into a later capture, capture a gallery route together with the deferred `document` route in one invocation; `document.png` is written after the galleries and must use the requested theme:

```sh
cargo run -p ui --example ui_snapshot -- \
  --routes design-gallery,design-gallery-tactile,document \
  --overlays none \
  --palette tide --style tactile --modes dark \
  --out /tmp/snapshots/gallery-restore
```

Run the same command without `--style` to check the default path; `document.png` must then use the seeded Precision style.

`--routes home-activity` captures Home with the seeded task fixtures, so the activity column shows the active Task queue rows (two running provider setup rows with progress and one queued row) and the completed, failed, and result-review activity entries. The run seeds the tasks and resyncs app state before the capture, then clears the tasks and resyncs again, so no other route or overlay sees the fixture tasks. Capture `home-activity,home` in one invocation and compare the second `home.png` with the `home.png` from a run without `home-activity`; the images match when the fixture state is cleared.

### Output Layout

Files are written with stable kebab-case names under `<out>/<locale>/<mode>/`. Captures are deterministic: the fixture pins the local clock used by the Home greeting and project relative times, the About data directory display path, and log record timestamps. Two runs of the same arguments produce byte-identical PNGs.

```text
<out>/
  zh-CN/
    light/
      welcome.png
      home.png
      projects.png
      assets.png
      plugins.png
      workspace.png
      settings-general.png
      settings-text-models.png
      settings-developer-unlocked.png
      settings-logs-seeded.png
      design-gallery.png
      design-gallery-2.png
      design-gallery-tactile.png
      design-gallery-tactile-2.png
      ...
      overlay-new-project.png
      overlay-command-palette.png
      overlay-canvas-context-menu.png
      overlay-media-viewer.png
      overlay-media-viewer-compare.png
      overlay-task-center.png
      ...
    dark/
      ...
```

Each written path is printed to stdout. On failure, a short error message is printed to stderr and the process exits with status `1`. An overlay that cannot be opened on this machine is printed as `skipped overlay <slug>: <reason>` and does not fail the run.

### Overlays

Overlay captures open the same dialogs, popovers and menus the app opens for a user, then keep the frame that follows the interaction:

| Slug | What it captures | Opened by |
| --- | --- | --- |
| `canvas-context-menu` | Canvas background menu with add node, clipboard, view and arrange actions | Right click on empty canvas |
| `canvas-node-context-menu` | Node card menu (remove from canvas, copy address) | Right click on a node card |
| `canvas-add-node-menu` | Add-node menu with media and generation node entries | Double click on empty canvas |
| `workspace-file-tree-context-menu` | File tree row menu (new file, rename, delete, reveal, refresh) | Right click on a file tree row |
| `workspace-tab-context-menu` | Tab menu (close, close others, close all, reopen) | Right click on a tab |
| `workspace-file-rename` | File rename dialog | File menu rename action |
| `workspace-file-delete-confirm` | File delete confirmation | File menu delete action |
| `workspace-files-delete-confirm` | Batch delete confirmation with every file tree row selected | File tree selection delete action |
| `hover-primary-button` | Welcome screen with the primary button hovered | Pointer over the button |
| `new-project` | New project dialog | New project action |
| `new-project-models` | New project dialog scrolled to the open default models | New project action |
| `command-palette` | Command palette | Command palette action |
| `quick-open` | Command palette in file mode | Quick open action |
| `settings-add-connector` | Add connector dialog | Connectors section |
| `settings-text-provider-editor` | Edit text provider dialog for the sample provider | Text models section |
| `settings-text-model-editor` | Edit text model dialog | Text models section |
| `settings-media-configure` | Media provider configuration dialog | Media models section |
| `settings-media-cost-reminder` | Media cost reminder dialog | Media models section |
| `settings-logs-export` | Export diagnostics dialog | Logs section |
| `projects-rename` | Rename project dialog | Projects page |
| `projects-delete` | Remove project dialog with the folder path and the unchecked-by-default move-to-trash checkbox | Projects page |
| `media-preview` | Media viewer in its dialog presentation | `MediaViewer::open` with generated PNG fixtures |
| `media-viewer` | Full-screen media viewer with a 24 frame filmstrip, file name, position and info column | `MediaViewer::open` with generated PNG fixtures |
| `media-viewer-compare` | The same viewer in slider comparison mode | `MediaViewer::open_compare` with two generated PNG fixtures |
| `task-center` | Task center popover with both result-review states (accepted with a remote id, and not accepted) plus one finished task | `TaskCenterPopover` in a dedicated window with seeded fixture tasks |
| `workspace-version-history` | Version history panel with a manual checkpoint, collapsed automatic checkpoints and a restore preview | `ProjectHistoryPanel` in a dedicated window over a semantic fixture project |
| `workspace-trash` | Trash panel with one replaced media entry, its reason and remaining days | `ProjectTrashPanel` in a dedicated window over a semantic fixture project |
| `plugin-permission` | Permission confirmation for the installed fixture package with its digest, id, version and canonical permissions | Plugins page install action |
| `plugin-install-assistant` | Opt-in install confirmation for the Prompt Kit 1.4.0 example package with its bundled skills and teams and the conversation plus network notice | Plugins page install action |
| `plugin-contribution-confirm` | Opt-in modal asking whether to allow a plugin to turn on selected assistant extensions | Plugin contribution confirmation event |
| `plugin-uninstall` | Destructive uninstall confirmation naming the fixture plugin | Plugin card overflow menu |
| `plugin-delete-data` | Second destructive confirmation for retained local data | Uninstall dialog leading action |
| `plugin-action-permission` | Node-action confirmation with the outbound destination list | Semantic node menu plugin action |
| `canvas-plugin-node-menu` | Node menu with the Plugin actions submenu expanded | Right click on a node, then Down × 3 and Right |
| `assistant-plugin-tool-approval` | Assistant panel with a plugin tool approval card showing plugin, tool, write access, arguments preview and source | Workspace assistant panel fixture |

The pointer captures use window coordinates that stay inside the sample-project layout at every supported size: the menu captures click the canvas, a node, a file tree row and a tab. `hover-primary-button` renders the Welcome step and targets the `welcome-new` element through the test window's element query, falling back to the fixed primary-button coordinates when the element is absent, in both `en` and `zh-CN`. `hover-primary-button` also prints the window cursor style reported by GPUI next to the written path, for example `hover-primary-button cursor_style=Arrow`.

The snapshot window is activated like a focused desktop window, so settings forms that fill their inputs through the active window show their stored values. The sample project seeds one text provider named `Snapshot Provider` with a single `Snapshot Model` entry so that the text model dialog has something to edit. It also installs a fixture media provider named `Snapshot Media` with image and video models, so both media provider dialogs can be captured. `canvas-arrange-spine` arranges a six-shot board and shows it at rest; the `-hover` and `-selected` variants put the pointer on the shared character card or select it, and `-far` zooms out to 25%. Use a large window such as `--size 2400x1500` for them, because cards have no elements below 45% zoom. `settings-developer-unlocked` opens the Developer section with the developer preference unlocked, and `settings-logs-seeded` shows the seeded log records with the newest record expanded. `settings-plugin-assistant` opens the assistant extensions page of the Prompt Kit example plugin with the hook running, and `settings-plugins-assistant-order` scrolls the installed plugins page to the assistant extension order list with two assistant plugins. The `plugin-contribution-confirm` and `plugin-install-assistant` overlays are opt-in and use the same assistant example fixture. Log record timestamps are pinned; the Logs page still uses the app's message redaction rules, so unregistered fixture records render as `log event`.

Overlays that need injected failures or user data are not captured: canvas save-conflict, overwrite and save-copy dialogs, document conflict and reload dialogs, the asset image and video viewers, error alerts and notifications, the window close confirmation, and the personalization reload and delete-memory confirmations. The agent history sheet is listed on the toolbar but `AgentPanel::open_history_sheet` is still an empty stub, so there is no overlay to capture. The version history and trash overlays seed a `history-sample` semantic project, open it for the capture, and reopen the sample project afterwards.

### Design Gallery

`design-gallery` and `design-gallery-tactile` render the shared components in `crates/ui/src/design` in every variant, size and state at the Precision and Tactile styles. Each style has two pages, captured as routes in a separate window that honours `--size` for the width and grows to fit its content: `design-gallery` and `design-gallery-2` for Precision, `design-gallery-tactile` and `design-gallery-tactile-2` for Tactile. The plain slugs also accept the whole style and expand to both pages.

- Page one covers actions, icon buttons and badges, inputs and choices, status, and forms.
- Page two covers disclosure and progress, surfaces, collections, layout, empty states, expressiveness and brand, generative art and media frames.
- After layout the window is resized to the measured content height, so every sheet ends 32 logical pixels below its last card at every window size instead of using a fixed page height.
- The generative art sheet covers seeds `0..20` for the Vivid, Soft and Muted tones.
- The media frame sheet covers the ready state, every placeholder state, all badges, Cover, filmstrip and viewer variants.
- The celebration tiers are seeded at a fixed frame offset so the captures are deterministic.
- Media fixtures and generated art are produced at runtime; the example commits no extra binary files.

## Interactive Component Gallery

`component_gallery` is a live inspector for the shared components in `crates/ui/src/design`. Unlike the static `design-gallery` snapshots, it lets you change props and theme settings and see the result immediately. Start it from the repository root:

```sh
./scripts/gallery.sh
# equivalent
cargo run -p ui --example component_gallery --features playground
```

The gallery lives behind the `playground` feature so the library build for the app does not include it.

The window has three areas:

- The top bar switches Precision/Tactile, palette, System/Light/Dark appearance and Reduce Motion.
- The sidebar filters the catalog by component name, category, module or origin. Stories are grouped by category; selecting one shows its preview and property panel.
- The preview shows the component with the current props and an event line. The property panel drives every state the story exposes (variant, size, disabled, selected, loading and story-specific values).

The catalog is `CATALOG` in `crates/ui/src/design/playground.rs`. Every entry declares its category, origin, module path, summary and concept icon. The property controls write to `PlaygroundProps` and call `cx.notify()`; the preview reads the same props on the next render. Render helpers return `impl IntoElement + use<>` so they do not capture the `Context` borrow.

To add a story:

1. Add a `StoryId` variant and a matching `CATALOG` entry.
2. Add the preview arm to `render_active_preview`.
3. Add the property rows to `render_active_controls` and any needed fields to `PlaygroundProps` and its `Default`.
4. Keep visible copy and layout on shared components and theme tokens; callbacks update props and call `cx.notify()`.
5. Run `cargo test -p ui --features playground design::playground`, `cargo test -p ui --test integration -- style_hygiene:: i18n::` and `cargo clippy -p ui --features playground --example component_gallery --tests -- --deny warnings`.

The smoke test renders every catalog story with default and stress props, all style/appearance/palette combinations, reduced motion and a sidebar filter. The gallery is a developer example, not an app route, so it is not part of `ui_snapshot`; its copy stays in English. Static regression coverage of every variant and state remains in the `design-gallery` snapshots above.
