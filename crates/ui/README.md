# `ui`

Desktop UI crate for Openflow built with GPUI and GPUI Kit.

## UI Snapshot Capture

`ui_snapshot` renders every Openflow route inside a fixed 1280×800 GPUI window using an isolated temporary data directory and saves deterministic PNG screenshots for visual review and regression checks. It never reads or modifies real user data.

Running the tool requires a GPU-capable desktop session because GPUI opens a real window and renders through the platform GPU backend, but it does not require macOS screen-recording permission because frames are read directly from GPUI's in-process renderer (`Window::render_to_image`).

### Usage

```sh
cargo run -p ui --example ui_snapshot -- --out /path/to/snapshots
```

### Flags

- `--out <dir>` (required): destination root directory for captured PNGs.
- `--routes <list>` (optional): comma-separated route slugs to capture (for example `home,projects,workspace,settings-text-models`, or `settings` for all settings sections). Defaults to all routes: `welcome`, `home`, `projects`, `assets`, `plugins`, `truman-map`, `workspace`, and every `settings-<section>` route.
- `--modes <list>` (optional): comma-separated appearance modes (`light`, `dark`). Defaults to `light,dark`.
- `--locale <en|zh-CN>` (optional): interface locale. Defaults to `zh-CN`.

### Output Layout

Files are written with stable kebab-case names under `<out>/<locale>/<mode>/<route>.png`:

```text
<out>/
  zh-CN/
    light/
      welcome.png
      home.png
      projects.png
      assets.png
      plugins.png
      truman-map.png
      workspace.png
      settings-general.png
      settings-text-models.png
      ...
    dark/
      ...
```

Each written path is printed to stdout. On failure, a short error message is printed to stderr and the process exits with status `1`.
