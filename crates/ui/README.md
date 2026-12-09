# `ui`

Desktop UI crate for Openflow built with GPUI and GPUI Kit.

## UI Snapshot Capture

`ui_snapshot` renders every Openflow route inside a fixed 1280×800 GPUI window using an isolated temporary data directory and saves deterministic PNG screenshots for visual review and regression checks. It never reads or modifies real user data.

The tool runs the real app state inside GPUI's `HeadlessAppContext`: text is shaped by the platform text system and frames are rendered off screen (Metal on macOS, wgpu on Linux), so it needs neither a display server nor screen-recording permission. It works on macOS and Linux; on Linux without a GPU, Mesa's lavapipe software Vulkan driver is enough. Windows is not supported yet because GPUI has no headless renderer there. Install CJK fonts (for example `fonts-noto-cjk`) on Linux, or `zh-CN` captures show missing glyphs.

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
