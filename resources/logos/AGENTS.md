# resources/logos

All exported files for the Openflow logo. This document explains which file to use in each scenario, how each platform integrates the logo, and how to re-export it when the logo changes.

The logo has three parts: an arch (the stage), a line rising from the base of the arch, and a light point at the end of the line. The exported files always use the Graphite palette colors:

| Variant | Arch and wordmark | Light point | Used for |
|---|---|---|---|
| Light (no suffix) | `#1A1A1A` | `#2563EB` | Light backgrounds |
| Dark (`-dark`) | `#EDEDED` | `#5B9BFF` | Dark backgrounds |
| Universal (`-universal`) | `#2F6FEB` | Same as the arch | Unknown background: favicon, README, social, third-party pages |
| Universal graphite (`-universal-graphite`) | `#757575` | Same as the arch | Neutral scenarios across all themes; pair with the blue universal version when color should be muted |
| Monochrome black (`-mono-black`) | `#000000` | Same as the arch | Monochrome printing, monochrome scenarios on light backgrounds |
| Monochrome white (`-mono-white`) | `#FFFFFF` | Same as the arch | Monochrome scenarios on dark or colored backgrounds |

`universal` is the single-color brand blue version: the arch and the light point are both `#2F6FEB`, and the light point separates from the background through the ring gap. 4.57:1 on white, 4.60:1 on black; about 3.65:1 on the app's dark panel `#1E1E1E`. The brand color is fixed and does not change with the `Paper` or `Tide` palettes or the user accent color.

`universal-graphite` is the neutral gray universal version: all shapes are `#757575`, 4.61:1 on white and 4.56:1 on black; about 3.62:1 on `#1E1E1E`. Its lightness is close to the brand blue `#2F6FEB`, so it can replace the blue version without changing the mark's visual weight; neutral gray does not compete with the accent colors of `Graphite`, `Paper` or `Tide`. Prefer the blue version for brand recognition; use the graphite version when color should be muted or the mark must coexist with any theme.

Except for the app icon and Web PNG icons, all files have a transparent background.

## Rules

* **Do not scale PNGs.** Each size is drawn separately per the [size rules](#size-rules), not scaled from the same image. When a pixel size is needed, choose the file whose name carries that size; if the size does not exist, draw and export it in Figma per the size rules; do not scale a neighboring size.
* **SVG is only for 64 px and above.** SVG is the geometry for large sizes; below 64 px the connecting line and ring gap become too thin. Use the PNG of the corresponding size in `mark/` for small sizes.
* **Choose the variant by background lightness.** In the UI, switch between light and `-dark` based on `ResolvedMode`; do not apply an inverted filter to the light version. When the background is unknown, use `-universal`; when a neutral version that does not compete with theme accent colors is needed, use `-universal-graphite`.
* **In GPUI, display SVG with `img()`, not `svg()`.** `svg()` takes only the shape's opacity and tints it monochrome with `text_color`, so the light point becomes the same color as the arch (see `gpui-pre`'s `src/elements/svg.rs`). Where the logo really must follow `text_color`, use the `-mono` variants; `-universal` and `-universal-graphite` always use brand colors and still use `img()`.
* **Do not hand-edit the files here.** To change the logo, edit the Figma source and re-export, see [Re-exporting](#re-exporting).

## Files

| Path | Contents |
|---|---|
| `logo.svg`, `logo-dark.svg`, `logo-universal.svg`, `logo-universal-graphite.svg` | Logo vector masters, 256 × 256 canvas |
| `logo-mono-black.svg`, `logo-mono-white.svg` | Monochrome logo vectors |
| `logo-wordmark.svg`, `logo-wordmark-dark.svg`, `logo-wordmark-universal.svg`, `logo-wordmark-universal-graphite.svg` | Logo plus the word "Openflow" (Inter SemiBold, letter spacing −2%), with the text converted to paths |
| `mark/logo-<N>.png` | Light logo, transparent background; `N` is 16, 24, 32, 48, 64, 128, 256, 512, 1024 |
| `mark/logo-dark-<N>.png` | Dark logo, same sizes |
| `mark/logo-universal-<N>.png`, `mark/logo-universal-graphite-<N>.png` | Universal monochrome logo, transparent background, same sizes |
| `mark/logo-mono-black-<N>.png`, `mark/logo-mono-white-<N>.png` | Monochrome logo, same sizes |
| `wordmark/logo-wordmark[-dark][@2x].png`, `wordmark/logo-wordmark-universal[@2x].png`, `wordmark/logo-wordmark-universal-graphite[@2x].png` | Wordmark PNGs, 586 × 153 at 1x |
| `macos/logo.iconset/` | macOS icon source PNGs, the 10 file names required by `iconutil` |
| `macos/logo.icns` | macOS app icon generated from `macos/logo.iconset` |
| `macos/AppIcon-dark-1024.png` | Dark app icon for macOS 26 Icon Composer; not used by macOS 15 and earlier |
| `windows/logo.ico` | Windows app icon containing eight PNG entries: 16, 20, 24, 32, 40, 48, 64, 256 |
| `windows/logo-<N>.png` | Per-size sources for `windows/logo.ico` |
| `linux/hicolor/` | freedesktop icon theme directory layout: `<N>x<N>/apps/openflow.png` and `scalable/apps/openflow.svg` |
| `web/` | `favicon.ico` (16, 32, 48), `favicon.svg` (universal), `favicon-<N>.png`, `apple-touch-icon.png` (180), `icon-192.png`, `icon-512.png`, `icon-512-maskable.png` |

`docs/images/logo.png` is a copy of `mark/logo-universal-1024.png` for the README; update both when the logo changes.

## Size rules

The logo geometry is determined by the arch height `H` (in pixels), with `u = H / 76`. The top of the arch is a semicircle with radius half the arch width; the center of the light point is 65.4% of the arch width from the arch's left edge and at the same height as the semicircle's center; the connecting line rises vertically from 36.5% of the arch width from the left edge at the arch base and curves with a cubic Bézier to directly below the light point.

| Arch height `H` | Line width | Ring gap | Light point diameter | Arch width ÷ arch height | Pixel-grid aligned |
|---|---|---|---|---|---|
| ≤ 14 | 1 | 1 | 3 | 0.80 | Yes |
| 15–20 | 1 | 1 | 4 | 0.76 | Yes |
| 21–28 | 1.5 | 1.5 | 5 | 0.74 | Yes |
| 29–48 | 2 | 2 | 7 | 0.72 | Yes |
| 49–96 | max(3.2u, 2.5) | Same as line width | 12.5u | 0.70 | No |
| > 96 | 3.2u | 3.2u | 11.2u | 0.684 | No |

When aligned to the pixel grid, the arch width is an integer with the same parity as the canvas width, so the arch can be centered on whole pixels; odd-width lines and odd-diameter light points have centers on half pixels.

The arch height's share of the container varies with canvas size; "≤ N" in the table means the canvas is no larger than N px:

| Container | ≤ 16 | ≤ 24 | ≤ 32 | ≤ 48 | ≤ 64 | ≤ 128 | ≤ 256 | Larger |
|---|---|---|---|---|---|---|---|---|
| Transparent-background logo (share of canvas) | 0.875 | 0.84 | 0.82 | 0.80 | 0.79 | 0.77 | 0.76 | 0.76 |
| macOS icon (share of the 824 body) | 0.70 | 0.65 | 0.65 | 0.61 | 0.61 | 0.58 | 0.565 | 0.553 |
| Windows, Linux, Web base plate (share of plate) | 0.78 | 0.74 | 0.70 | 0.67 | 0.65 | 0.63 | 0.61 | 0.61 |

The Windows, Linux and Web base plate is a rounded square with a corner radius of 22% of the plate side; padding is 1 px when the canvas is ≤ 24 px, otherwise 1/16 of the canvas. `apple-touch-icon.png` and `icon-512-maskable.png` are full-bleed with no padding, with arch heights of 112 px and 256 px respectively.

## Platform integration

### macOS

The app icon follows Apple's icon grid: a 1024 canvas, a centered 824 × 824 body, 100 on each side, and a corner radius of 185.4 (continuous-curvature rounded corners); the shadow is already drawn in the image.

* **When packaging**: copy `macos/logo.icns` into the `.app`'s `Contents/Resources/` and set `CFBundleIconFile` to `logo` in `Contents/Info.plist`. The Dock, Finder and app switcher all read the icon from there.
* **When not packaging**: run the executable directly (for example `cargo run`), and the Dock shows the system's generic application icon.
* **Regenerating the icns**: run `iconutil -c icns macos/logo.iconset -o macos/logo.icns` in this directory.
* macOS 15 does not support setting a separate dark icon for a Mac app; the Dock always shows `logo.icns`.

### Windows

The executable's icon resource uses `windows/logo.ico`. To replace a size, first update the corresponding PNG in `windows/`, then repack `windows/logo.ico`: all eight entries are stored as PNG, ordered from smallest to largest.

### Linux

Copy all of `linux/hicolor/` to `/usr/share/icons/hicolor/` (for a single-user install, copy it to `~/.local/share/icons/hicolor/`) and write `Icon=openflow` in the `.desktop` file.

### Web

| File | Usage |
|---|---|
| `favicon.ico`, `favicon.svg` | `<link rel="icon">`; the SVG version for browsers that support it; `favicon.svg` uses the universal version, visible on both light and dark tab bars |
| `apple-touch-icon.png` | `<link rel="apple-touch-icon">`; full-bleed with no rounded corners, iOS applies its own corner rounding |
| `icon-192.png`, `icon-512.png` | The Web App Manifest `icons` |
| `icon-512-maskable.png` | The Web App Manifest icon with `"purpose": "maskable"`; the logo sits inside the central safe area |

## Re-exporting

The source is in the Figma file `Openflow` (file key `DoruiFxLIlXrBfCn0tEFkG`), Logo page, "04 · Export" frame.

* **Node names are the export paths**, relative to this directory. Nodes with the `svg/` prefix export as SVG at the root of this directory.
* **File names need manual correction**: Figma export replaces `/` with `-` and drops `@`. So `__2x` in node names must be changed back to `@2x`; wordmark `@2x` versions are exported at 2× scale.
* **Background of dark and white monochrome nodes**: the dark background behind them in the frame is a separate preview rectangle and is not part of the exported node; the export is transparent. If a `<rect>` background appears in the exported SVG, delete it.
* **Universal nodes**: blue `svg/logo-universal`, `mark/logo-universal-<N>`, `svg/logo-wordmark-universal`, `wordmark/logo-wordmark-universal`; graphite `svg/logo-universal-graphite`, `mark/logo-universal-graphite-<N>`, `svg/logo-wordmark-universal-graphite`, `wordmark/logo-wordmark-universal-graphite`. All blue shapes are filled with `#2F6FEB`, all graphite shapes with `#757575`; neither has a background, and the exported SVG should contain only that one fill color. Export wordmarks once at 1x and once at 2x, with `@2x` in the 2x file name.
* **Adding a size**: redraw per the [size rules](#size-rules). Do not copy an existing node and scale its layers, which is proportional scaling. Universal blue/graphite versions can be copied from the light node of the same size and only recolored, with the geometry unchanged.
