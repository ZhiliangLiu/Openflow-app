# Openflow Media Presentation

This document specifies how images, video, and audio are presented in Openflow: thumbnails and aspect ratios, sizes for each scenario, views and density, loading, error and AI generation states, preview and viewer, video and audio playback, metadata, selection, drag and drop, background and color, and performance. Visual tokens are in [Design Language](DESIGN_LANGUAGE.md), the viewer's page composition in [Page Layout · Full-Screen Media Viewer](LAYOUT.md#g-full-screen-media-viewer), and scenario-based lookup in [the design documentation index](README.md).

Components or tokens marked **NEW** do not exist yet; interfaces are in [Component Interfaces · Media](COMPONENTS.md#media).

## Current State and Capability Boundaries

### Existing in Code

| Capability | Location | Current state |
| --- | --- | --- |
| Thumbnail cache | `crates/ui/src/canvas/node_card.rs:41` `ThumbnailCache` | Background decoding (`:95`), LRU 64 entries (`:20`), byte budget 256 MB for the canvas (`canvas/panel.rs:71`) and 128 MB for assets (`home/assets.rs:274`); invisible pending decode tasks are dropped on the next frame (`:126-131`); failed keys are recorded in `failed` and not retried |
| Thumbnail decoding | `node_card.rs:595-619` | Longest side scaled to 160 px (`THUMBNAIL_BUCKET_PX`, `:21`; same value on the assets page, `home/assets.rs:43`), generating a `RenderImage` directly |
| Canvas image node | `node_card.rs:433-466` | Card width 220 (13.75 rem), image height 120 (7.5 rem), `ObjectFit::Cover` |
| Asset grid | `home/assets.rs:36-38`, `:1102-1188` | Row height 174, minimum card width 190, gap 8, image area 110 high Cover; 1–6 columns; only images have thumbnails, other types show icons; prefetch one screen above and below (`:119-124`) |
| Image viewer | `home/asset_viewer.rs` | Inside a Dialog, viewport 50% × 55% (`:20-21`); zoom 25%–800%, step 1.25 (`:22-24`); ←/→, Esc, +/−, 0 keys (`:94-125`); drag to pan; wheel zooms directly (`:303-310`); predecodes one image before and after (`:127`); wraps at the ends (`:65-83`) |
| Video | `home/asset_viewer.rs:505-549` | No playback; shows an AlertDialog saying it cannot be previewed and offers "Show in Finder" |
| Audio | — | No playback, no waveform |
| AI attachments | `home/home.rs:37-38`, `:718-760` | At most 20, 100 MB each; shown as a paperclip + file name chip, no thumbnail |
| Generation states | `crates/app/src/media_generation.rs:40-48` | `Queued`, `Running`, `Succeeded`, `Failed`, `Cancelled`, `Interrupted`, `ResultUnknown` |
| Asset types | `crates/app/src/contracts.rs:2023-2030` | `Directory`, `Image`, `Video`, `Audio`, `Document`, `Model3d`, `Other` |

### GPUI Capabilities

| Capability | Basis | Constraint on the design |
| --- | --- | --- |
| `img` supports avif, jpg, png, gif, webp, tiff, bmp, ico, hdr, exr, qoi, svg, etc. | `gpui-pre-0.3.15/src/elements/img.rs:208-213` | Unsupported formats (PSD, HEIC, RAW) go to the "unsupported" state |
| `ObjectFit::{Fill, Contain, Cover, ScaleDown, None}`, all center-aligned | `style.rs:29-40`, `:42-110` | No focal point parameter; when focal cropping is needed, crop during decoding before handing the image to `img` |
| Loading and failure placeholders: `with_loading` (shown only after 200 ms), `with_fallback` | `img.rs:28`, `:162`, `:169` | Thumbnails with self-managed caches do not go through this path; MediaFrame draws its own placeholder |
| GIF / animated image frame-by-frame playback, stops on the first frame under reduced motion | `img.rs:312-325` | Animated images in the grid must show the first frame, so decode the first frame yourself |
| EXIF orientation applied during decoding | `platform.rs:3472-3478` | Openflow's own decoding (`node_card.rs:596`, `asset_viewer.rs:201` use `image::open`) does not apply orientation, so phone photos lie sideways and this must be added |
| No color management: decoded to RGBA, ICC not read | `platform.rs:3462-3480` | Always display as sRGB; images with other profiles are noted in the info |
| Transparent checkerboard background `checkerboard(color, size)` | `color.rs:841` | Transparent areas are drawn directly with the background, no bitmap needed |
| `surface()` shows `CVPixelBuffer`, macOS / iOS only | `elements/surface.rs:13-17`, `:36` | macOS video can display with zero copy; other platforms need per-frame conversion to `RenderImage` |
| External file drag-in `drag_over::<ExternalPaths>` / `on_drop` | `home/home.rs:688-691`, `library/node-graph/src/element.rs:204` | Already used on home and canvas |
| Drag-out to the system `external_drag_payload` | `elements/div.rs:665`; macOS `gpui-pre-macos-0.3.15/src/window.rs:2416`, Wayland `gpui-pre-linux-0.3.15/src/linux/wayland/window.rs:2132` | Windows and X11 do not support drag-out; provide an alternative |
| Clipboard images `ClipboardEntry::Image` | `platform.rs:3246` | Images can be copied and pasted |
| Variable row height virtual list `list` + `ListState` | `elements/list.rs:24`, `:313` | Equal-height row layouts can be virtualized |
| Dashed borders `border_dashed` | `styled.rs:500` | Drop targets, missing files |

Video and audio play in the app, with each platform using the system media stack; see [Playback Backends](#playback-backends).

Kit's default icon set has only 106 icons (`gpui-kit-assets-0.12.0/default-icons.txt`), including `play`, `pause`, `circle-alert`, `triangle-alert`; the media icons needed here — `image-off`, `film`, `music`, `audio-lines`, `volume-2`, `volume-x`, `repeat`, `sparkles` — are in the full Lucide set and are added to `ExtraIcons` in the existing way (`crates/ui/src/assets.rs:8`).

## Thumbnails and Aspect Ratios

In one sentence: **Cover for browsing, Contain for judging.**

| Scenario | Fill | Reason |
| --- | --- | --- |
| Grid browsing (assets, project covers, pickers, attachments) | Cover, uniform frame ratio | A tidy grid is easy to scan; the full image is seen in preview |
| Canvas nodes, inspector, details column, viewer, compare, generation results | Contain, keep original ratio | Creators need to judge composition, and it must not be cropped |
| List row thumbnails | Cover 1:1 | Identification only |

- **Focal position**: center crop by default. If a generation result comes back with a subject box from the provider, or the user sets a focal point in the details, crop by the focal point during decoding before handing the image to `img` (`ObjectFit` can only center, see the table above). The focal point is stored as normalized 0–1 coordinates with the asset metadata.
- **Letterbox area**: blank space left by Contain uses the neutral media background ([Background, Transparency, and Color](#background-transparency-and-color)), not `surface.sunken`, to avoid tinting from a chromatic palette.
- **Canvas node ratio**: fixed width 220, image height = clamp(220 ÷ aspect ratio, 124, 293), so 16:9 to 3:4 display at their original ratio, and extreme ratios outside that range are contained within the frame. Node height changes with the image, and port positions are computed accordingly.
- **Extreme ratios** (aspect ratio > 3 or < 1/3, for example tall images and banners): after Cover in the grid, show a small `↔` or `↕` badge in the bottom-right corner indicating heavy cropping.
- **Orientation**: all in-house decoding paths apply EXIF orientation first, then compute ratio and crop.

## Sizes

| Scenario | Frame (logical px) | Ratio | Corner radius | Badges |
| --- | --- | --- | --- | --- |
| Canvas image / video node | Width 220, height 124–293 | Original ratio | `radius.sm` | Video duration bottom right; generation node status dot top left |
| Asset grid | By density, see below | 1:1 or 4:3 | Card inner radius (`radius.card` − border − inset) | Type badge (non-image), duration, extreme ratio |
| Project cover (projects page) | Card width ≥ 240 | 16:10 | Top two corners `radius.card` | Status |
| Home "Continue creating" large card | Spans 2 columns | 16:10 | `radius.card` | — |
| AI input attachment | 56 × 56 | 1:1 | `radius.sm` | Remove button (hover) |
| Images in AI messages | Single image max 320 × 240; multiple images in two columns, each cell 156 × 156 | Single original ratio, multiple 1:1 | `radius.md` | — |
| Asset picker (Popover / Dialog) | 96 × 96 | 1:1 | `radius.sm` | Selection check |
| Details column / inspector | Column width − 32, max height 240 | Original ratio | `radius.sm` | — |
| Viewer filmstrip | Height 56, width 40–100 | Original ratio | `radius.xs` | Current item 2 px `accent.default` outer frame |
| List row | 40 × 40 | 1:1 | `radius.xs` | — |

**Decoded size**: target pixels = frame size × `window.scale_factor()`; for Cover, "enough to cover the frame" (the short side reaches the corresponding frame edge), for Contain, the long side. Take the smallest step from 128 / 256 / 512 / 1024 / 2048 that is not smaller than the target; thumbnails cap at 1024, the viewer caps at 4096 (the existing viewer already picks by viewport and scale factor, `asset_viewer.rs:420-422`). The current 160 step is below the 440 needed by a 220-wide canvas node on a 2× screen, so thumbnails are upscaled and look blurry.

## Views and Density

| View | When | Rule |
| --- | --- | --- |
| Grid | Default view for assets, projects, pickers | Uniform frame ratio, Cover; columns computed automatically by minimum card width ([Page Layout · Grid](LAYOUT.md#content-width-and-grid)) |
| Equal-height rows | Generation result gallery, assets page "Keep ratio" option | Target height 200 per row, images keep their original ratio, fill the row width, the last row is not stretched; virtualized with variable-height `list` |
| List | Many files, when attributes need comparing | Row height 48: thumbnail 40, name, type, dimensions or duration, size, modified time; columns sortable |

No masonry: GPUI has no masonry layout, and after distributing into columns it is hard to virtualize and keyboard navigation order is unintuitive; equal-height rows provide the same "keep ratio" effect.

Grid density (the assets page density switch, persisted to the UI preference):

| Density | Minimum card width | Image area ratio | Text | Gap |
| --- | ---: | --- | --- | ---: |
| Compact | 120 | 1:1 | File name only, one line; metadata in a Tooltip | 8 |
| Standard (default) | 180 | 4:3 | File name + "type · size" | 12 |
| Comfortable | 260 | 4:3 | File name + "type · size" + dimensions or duration | 16 |

Text sits below the image, not over the asset image ([Background, Transparency, and Color](#background-transparency-and-color)).

## Loading

| Stage | Display |
| --- | --- |
| Not yet decoded | Neutral background in the frame + 16 px type icon `text.muted`; no Spinner, no Shimmer |
| Decoded, frame has been visible for more than 100 ms | Image fades in with `motion.fast` |
| Decoded, frame just appeared (cache hit or within 100 ms) | Shown directly, no fade, to avoid flicker while scrolling |
| Viewer opens | First show the cached thumbnail (Contain, scaled up), then cross-fade with `motion.fast` when full-size decoding finishes |
| Viewer switches to the next image | Show immediately if predecoded; otherwise as above |

- Shimmer only means "AI is generating", not file loading; the two kinds of waiting are visually distinct.
- Decoding failures are not retried until the file's modified time (`ThumbnailKey::revision_tag`) changes.

## Error States

| Case | Display in frame | Available actions |
| --- | --- | --- |
| Corrupt or undecodable | `image-off` icon 16 + `Caption` "无法预览" (Can't preview) | Show in Finder, delete |
| File referenced by the project does not exist | 1 px `border_dashed` `border.default` frame + `image-off` + "找不到文件" (File not found) + original file name `Metadata` | Relocate…, remove from project |
| Unsupported format (PSD, HEIC, RAW, etc.) | Type icon + extension badge (`Metadata` uppercase, e.g. "PSD") | Open with default app, show in Finder |
| Too large (pixel count > 100 MP or decoding times out after 5 s) | Same as "Can't preview", text "图片过大，无法预览" (Image too large to preview) | Open with default app |
| No read permission | `circle-alert` + "没有读取权限" (No read permission) | Show in Finder |
| Remote image not authorized (in Markdown, AI replies) | `image-off` + "未加载远程图片" (Remote image not loaded) + domain `Metadata` | Open in browser |
| Video / audio codec unsupported by the platform media stack | If a cover frame exists, show the cover frame (see the FFmpeg condition in [Playback Backends](#playback-backends)), otherwise the type icon; in the viewer show InlineAlert Info "此编码无法在应用内播放" (This codec can't play in the app), not an AlertDialog | Play with default app, show in Finder |
| Playback error | Stop on the last frame, InlineAlert Warning above the control bar "播放中断" (Playback interrupted) | Retry, play with default app |

Error-state text is always `text.secondary`, never `status.danger`: a file problem is not a user error.

## AI Generation States

Generation result placeholders are drawn **at the requested ratio from the start**, so the layout does not jump when they finish.

| State (`media_generation.rs:40-48`) | In frame | Text | Actions |
| --- | --- | --- | --- |
| `Queued` | Neutral background + low-opacity GenerativeArt (seeded by task ID) | "排队中" (Queued), "排队中 · 第 3 位" (Queued · position 3) when there is a position | Cancel |
| `Running` | Kit Shimmer covering the whole frame; a 4-high progress bar at the bottom (determinate when the provider reports a percentage, filled with `accent_gradient()`; otherwise no progress bar) | "生成中 · 0:12" (Generating · 0:12), elapsed `Metadata` | Cancel |
| `Succeeded` | [Generation reveal](DESIGN_LANGUAGE.md#motion-patterns); add a glow-tier celebration when the user is viewing it | — | Open, regenerate, variants |
| `Failed` | `status.danger_surface` background + `circle-alert` 16 `status.danger` | One-line reason (localized copy from the error code, [Copy and Formatting · Errors](WRITING.md#error-messages)) | Retry, view details |
| `Cancelled` | Neutral background | "已取消" (Cancelled) | Regenerate |
| `Interrupted` | Neutral background + `triangle-alert` `status.warning` | "已中断：应用在生成时关闭" (Interrupted: the app quit while generating) | Retry |
| `ResultUnknown` | Neutral background + `triangle-alert` `status.warning` | "未收到结果，供应商可能仍在生成" (No result received; the provider may still be generating) | Check result, retry |

- When several variants generate at the same time, each variant gets its own placeholder frame and completes independently; completion order does not affect position.
- Running generations count in the status bar task entry ([Common Patterns · Long Tasks and Queues](PATTERNS.md#long-tasks-and-queues)).
- Failed, interrupted, and result-unknown states keep the original prompt and parameters, so "Retry" does not require re-entering them.

## Preview and Viewer

The viewer is a **NEW** MediaViewer replacing the Dialog version in `home/asset_viewer.rs`; composition in [Page Layout · Full-Screen Media Viewer](LAYOUT.md#g-full-screen-media-viewer).

Every preview entry (canvas cards, candidates, Inspector, asset library, trash, messages, tasks, file tree) opens through `MediaViewer::open`. Do not add a second preview surface.

One session has two presentations, and switching keeps the item, the player and the decoded image:

| Presentation | Content | Leaves with |
| --- | --- | --- |
| Dialog (default) | Panel fitted to the media, at most 85% of the window, on `surface.scrim`; title, queue, full screen and close. The top bar stays visible. No zoom, filmstrip, info column, backdrop or comparison | `Esc`, close, click on the scrim |
| Full screen | Full layout with zoom, filmstrip, info column, backdrop, comparison | `Esc` or `F` back to the dialog; `Esc` closes when the session never was a dialog |

`Settings > General > Media preview` selects the presentation a session starts in; switching inside a session does not change it. Comparison always runs in full screen.

### Loading Order

- The first frame shows the thumbnail the caller passes in `ViewerOrigin::thumbnail`; it stays until the decoded image is ready, so callers pass it whenever they have one. Without it, the 512 px copy in the disk cache shows first when there is one. The original is decoded once either way.
- Until the current item is ready, only the current item is requested. Neighbors and the filmstrip follow.
- The dialog decodes at the full-screen Fit size, so switching needs no second decode.
- After zooming stops for `motion.normal`, the image is requested at the displayed size. Panning requests nothing.
- Closing the viewer drops failed items and images of items with `revision` 0, so the next session reads the file again. Pass the modification time as `revision` to keep a decoded image between sessions.

### Opening and Closing

- Opening from the grid or a message image passes the source frame position. The viewer draws a moving image itself: using the cached thumbnail, it transitions from the source frame to the Contain target frame with `motion.slow` + `easing_move`; the background fades in with `motion.normal`; the top bar and filmstrip fade in with `motion.fast` after the transition ends. This is absolute positioning and size transition inside the viewer, requiring no element transforms. The dialog presentation does not use this transition; it fades in with its scrim.
- On closing, if the source item is still in the visible area, reverse back to the source frame; otherwise fade out with `motion.fast`.
- Reduced motion: `motion.fast` cross-fade, no movement.
- After opening, focus is in the viewer; after closing, focus returns to the source item, which scrolls into view.

### Zoom and Pan

Zoom is available in full screen only. Returning to the dialog resets it to fit.

| Operation | Behavior |
| --- | --- |
| Default | Fit the window (Contain); small images are not scaled up (`ScaleDown` semantics) |
| Double-click | Toggle between "fit" and 100% (1 image pixel = 1 physical pixel), centered on the pointer position |
| Pinch, `Cmd/Ctrl` + wheel | Zoom centered on the pointer, 25%–800% |
| Unmodified wheel / two-finger scroll | Pan when zoomed in; does nothing in fit state. The current "wheel zooms directly" (`asset_viewer.rs:303-310`) changes to this rule |
| Drag | Pan when zoomed in; image edges can be dragged at most to the viewport center and cannot be dragged out of view |
| `+` / `-` / `0` / `1` | Zoom in, zoom out, fit, 100% |
| Top bar buttons | Zoom in, zoom out, fit; hidden in comparison, where the top bar needs the space |

Zoom percentage is shown in the top bar as `Metadata`; zoom value changes are not animated, and panning follows the pointer.

### Previous and Next

- `←` / `→`, or 40 circular buttons appearing at the left and right edges on hover (16 from the edge).
- Stops at the first and last items, with the corresponding button disabled; no wrap (it currently wraps, `asset_viewer.rs:65-83`, which makes users lose their place).
- The top bar shows "3 / 24". The filmstrip (Wide and above) centers the current item; clicking jumps to it.
- Zoom mode is preserved when switching: switching in fit state stays fit; switching while zoomed returns to fit.

### Compare

For comparing generation variants or before/after edits. Entries: "Compare" in the viewer top bar (`C`), or select two items in the grid and choose "Compare".

| Mode | Rule |
| --- | --- |
| Side by side | Two images side by side at equal width, zoom and pan synchronized; each has a `Caption` label at the top ("原图 / 结果" (Original / Result) or the variant name) |
| Slider | Two images overlap, a vertical divider can be dragged, the left side shows the before image and the right side the after image; divider 2 px `surface.raised` + 24 circular handle; implemented by width clipping (outer `overflow_hidden`, width = divider x) |

The divider handle can receive focus, and `←` / `→` move it 5% each time. When the two images differ in size, both are contained and aligned to the same frame.

### Keyboard

`←` `→` previous / next; `Esc` step back or close; `F` dialog / full screen; `+` `-` `0` `1` zoom; `Space` play / pause (video, audio); `I` info column; `C` compare; `Delete` enter delete (undoable assets use the hold-to-confirm toolbar button; holding the key down also works).

## Playback Backends

Video and audio play in the app ([Design Language · Decided](DESIGN_LANGUAGE.md#decided) #13, #14, #19). The repository currently has no playback dependency (`crates/media/Cargo.toml` depends only on `logging` and `types`). Each platform uses its built-in media stack behind a unified Openflow playback interface; UI components depend only on that interface and never call platform APIs directly. The TypeScript version plays through the system WebView's `<video>` / `<audio>` (master branch `apps/web/src/components/agent/mentionContent.vue:8-9`), which bottoms out in the same three platform stacks, so supported formats match the old version.

| Platform | Media stack | Video frames into GPUI | Cover frames, hover preview frames, waveform |
| --- | --- | --- | --- |
| macOS | AVFoundation | Decoded output `CVPixelBuffer`, displayed zero-copy via `surface()` (`gpui-pre-0.3.15/src/elements/surface.rs:13-17`, `:36`; `window.rs:5677` `paint_surface`). `surface()` compiles only on macOS / iOS | AVFoundation's own frame extraction and reading |
| Linux | GStreamer | Frames copied to CPU-side BGRA, generating a `RenderImage` displayed via `paint_image` (`window.rs:5575`); after switching frames, release the previous frame from the atlas with `window.drop_image` (`window.rs:5697`) | GStreamer pipeline frame extraction and PCM decoding |
| Windows | Media Foundation | Same as Linux | Media Foundation read interfaces |

Interface constraints (the concrete traits, threading model, and owning crate are decided by the phase-three playback interface design task):

- Decoding, audio output, and A/V sync happen inside the media stack with audio as the master clock; the UI thread only receives "current frame + current time + state" and never decodes.
- On non-macOS platforms, frame resolution does not exceed display size × `window.scale_factor()`; no new frames are produced when not playing, and no animation frames are requested.
- At most one playback stream exists app-wide at any moment; hover preview frame extraction and waveform computation run serially in the background and are cancelled when leaving the visible range.
- Playback state (`PlaybackState`) is a global singleton that is not destroyed on route changes; this is the prerequisite for the mini player and cross-page playback.
- FFmpeg is used only for processing (transcoding, trimming, concatenation), not playback. The TypeScript version downloads it on first need (master branch `apps/web/src/components/settings/ffmpegRequired.vue`); the Rust version already has the corresponding copy (`crates/ui/locales/media.yml:17-25`), and the settings page `FfmpegSettingsTab` is still empty (`crates/ui/src/settings/media.rs:1`). Cover frames, hover preview frames, and waveform peaks are provided by the platform stack by default; only when the platform stack reports "codec unsupported" (common when Linux lacks the corresponding GStreamer plugin or Windows lacks a system extension such as HEVC) and FFmpeg is installed does FFmpeg extract these three kinds of data. Even then in-app playback is not possible, handled per [Error States](#error-states).

## Video

| Item | Rule |
| --- | --- |
| Cover frame | The earlier non-black frame at 1 s or at 10% of the duration; decoded and cached per the thumbnail rules; the grid, canvas nodes, attachments, and the viewer all show the cover frame before opening |
| Duration badge | Bottom right of the cover frame, `Metadata` "0:10", `surface.scrim` background, white text, `radius.sm`; hidden when the duration is unknown |
| Hover preview | On grid cards and canvas nodes, the pointer's horizontal position maps to time, showing the closest of 10 pre-extracted frames; a 2 px progress line at the bottom in `accent.default`; no sound; returns to the cover frame on exit. Preview frames are extracted in the background on first hover, cached in the project cache directory, and invalidated by file modified time |
| Playback in the viewer | In MediaViewer, video is shown with Contain on `media_backdrop`, control bar below; the cover frame is shown first on open and replaced directly when the first frame is ready (no fade, to avoid flicker) |
| Autoplay | The grid and canvas never autoplay. In the viewer, clips ≤ 15 s autoplay muted and loop (generated clips are commonly 5 / 10 / 15 s, `home/home.rs:1407`); videos > 15 s stay on the cover frame awaiting play. No autoplay under reduced motion |
| Sound | Autoplay is always muted; after the user enables sound manually, volume and mute state are remembered for this session |
| Loop | ≤ 15 s loops by default, others do not loop by default; toggled on the control bar |
| Control bar | FloatingToolbar at the bottom of the viewer, 16 from the bottom, not overlaid on the image with a gradient mask. Contents: play / pause, "0:03 / 0:10" (`Metadata`), timeline (Kit Slider; hovering shows a Tooltip with time and a 160-wide preview frame), loop, mute / volume, speed (0.5 / 1 / 1.5 / 2). Fades out after the pointer is still for 2 s during playback |
| Dragging the timeline | While dragging, show the nearest keyframe (fast seeking); on release, seek precisely to that time; no sound while dragging |
| Buffering and loading | When there is still no first frame after `LOADING_DELAY` (200 ms, `img.rs:28`), show a 16 px Spinner in the center of the image; no percentage |
| In canvas | Nodes show only the cover frame and hover preview; after selecting a node, `Space` plays inside the node (starts muted, control bar simplified to play / pause + progress line), other nodes do not play |
| Simultaneous playback | Only one video or audio plays at a time app-wide; starting a new one pauses the others |
| Lifecycle | Stop and release decoding resources when closing the viewer, leaving the canvas viewport, or closing the project; continue playing when the window loses focus, pause video when minimized (audio continues) |

Video keyboard (in the viewer, when the video has focus): `Space` play / pause; `Shift+←` / `Shift+→` back / forward 5 s; `,` / `.` frame by frame; `M` mute; `L` loop. `←` / `→` are reserved for previous / next asset.

## Audio

| Item | Rule |
| --- | --- |
| Waveform | Compute peaks once in the background (one min / max pair per logical px), cached by file modified time; drawn as 2 px wide vertical bars with 1 px gaps via `paint_quad` inside `canvas()`; unplayed portion `text.muted`, played portion `accent.default`; height 32 in cards, 64 in the viewer; when peaks are not ready, draw a 1 px `border.default` center line |
| Card | Waveform centered on a neutral background, 28 circular play button on the left, duration badge bottom right; type icon `audio-lines` in `category(Audio)` color |
| Canvas audio node | Waveform + play button + duration, width 220, height 72 |
| Playback | Clicking the waveform seeks to that position; `Space` play / pause (when the card or node has focus); in the viewer the control bar is the same as video (no picture-related items other than speed) |
| Mini player | Appears when audio is playing and the user has left its page: in the workspace at the left of the status bar, on other pages above the workspace row at the bottom of the global sidebar; 24 high, with play / pause, name (truncated), "0:42 / 2:10", close; clicking the name returns to the source |
| Cross-page playback | Continues when switching routes, switching tabs, or opening settings; stops when closing the project, deleting the file, or starting another video / audio |

## Metadata

| Type | Fields (fixed order) |
| --- | --- |
| Image | Dimensions `1920 × 1080` · format · size · color ("sRGB"; append "含透明" (with transparency) when it has transparency; show "Display P3，按 sRGB 显示" (Display P3, shown as sRGB) when another profile is present) · modified time |
| Video | Duration · dimensions · frame rate `24 fps` · codec · size · modified time |
| Audio | Duration · sample rate `48 kHz` · channels · format · size · modified time |
| Generation provenance | Model · prompt · parameters (ratio, duration, seed) · generation time · source node (link, click to locate on the canvas) · cost (when the provider returns it) |

- Use Kit `DescriptionList` in the details column and viewer info column: label column 88 wide `Caption` `text.secondary`, value `Body`, numbers and dimensions `Metadata`.
- The prompt shows 4 lines by default with "expand" when longer; the adjacent "copy" button uses icon confirmation.
- Cards show only the name and one line of metadata; in the generation gallery the model name appears as a small badge in the bottom-left on hover.
- Format rules (numbers, durations, sizes, times) are in [Copy and Formatting · Data Formats](WRITING.md#data-formats).

## Selection and Multi-Selection

General rules are in [Common Patterns · Multi-Selection and Bulk Actions](PATTERNS.md#multi-selection-and-bulk-actions). Media grid specifics:

- The selection frame is drawn outside the image: 2 px `accent.default` outset stroke with a 2 px surface-color gap to the image; an 18 circular check badge in the top-left (`accent.default` background, white check). **Do not overlay a selection tint on the image.**
- In multi-select mode, unselected cards show an empty circle in the top-left on hover; clicking the circle toggles selection without opening.
- `Space` opens the viewer on the selected item (quick preview); `Enter` or double-click opens the corresponding editing location (an image in the viewer, a project in the workspace).
- Drag on empty grid space to marquee-select (same visuals as the canvas marquee: `accent.default` 1 px edge + `accent.subtle` background).

## Drag and Drop

| Direction | Source → Target | Result | Basis |
| --- | --- | --- | --- |
| Drag in | System files → asset grid | Import into the current folder | `ExternalPaths` |
| Drag in | System files → canvas | Create the corresponding media node at the drop position | `node-graph/src/element.rs:204` |
| Drag in | System files → AI input | As an attachment, subject to the 20 / 100 MB limits (`home/home.rs:37-38`) | `home/home.rs:688-691` |
| Drag in | System files → document | Insert an image | — |
| In-app | Asset card → canvas / input / document | Create node / attach / insert | `on_drag` + `on_drop` (`div.rs:592`, `:639`) |
| Drag out | Asset card / viewer image → system | Copy the file to the target location | `external_drag_payload`, macOS and Wayland only |

- Drag preview: 64 × 64 thumbnail at 80% opacity; a count badge in the top-right when there are multiple items.
- Drop target highlight: 2 px `border_dashed` `accent.default` + `accent.subtle` background, with a centered `Caption` stating the result, for example "松开以导入到 角色" (Release to import into Characters).
- Unsupported types: the target is not highlighted, the cursor is not-allowed (`CursorStyle::OperationNotAllowed`, `platform.rs:3184`), and on release a Toast states which files were skipped and why.
- Windows and X11 cannot drag out: card menus and the viewer offer "Copy" (write the image to the clipboard) and "Show in File Explorer".

## Background, Transparency, and Color

- **Neutral media background**: **NEW** `AppTheme::media_backdrop(MediaBackdrop)`, fixed values with zero saturation, independent of palette: `Dark` L 8%, `Light` L 96%, `Gray` L 46%, `Checker` checkerboard. The viewer defaults to `Dark` / `Light` by appearance, switchable in the top bar, with the choice kept for the session. Letterbox areas and loading backgrounds in grids and nodes also use the neutral background (L 14% / L 92% by appearance).
- **Transparency**: draw a checkerboard under images with an alpha channel, `checkerboard` (`color.rs:841`), cell edge 8 in the grid and 12 in the viewer; the two colors are neutral grays L 86% / 96% (Light) and L 20% / 26% (Dark).
- **No tinting**: never overlay any color layer, gradient mask, opacity change, or grayscale on the artwork's pixels. The only exceptions are: unavailable items at 50% overall opacity; the 48 px text mask at the bottom of the large project cover card (E1 feature row), used only for project covers and never for assets whose picture needs judging.
- **Selection and hover**: drawn outside the image (outset stroke, shadow), never on the image.
- **Color space**: always display as sRGB (GPUI does no color management, see above); images with other ICC profiles are noted in metadata and not converted.
- **Appearance**: the media itself is identical in light and dark modes; only the surrounding neutral background changes with the mode.

## Performance

| Rule | Value |
| --- | --- |
| Decoding runs on a background thread (`background_spawn`); the main thread only receives `RenderImage` | Already satisfied (`node_card.rs:95`) |
| Decode at display size, steps in [Sizes](#sizes) | Thumbnails ≤ 1024, viewer ≤ 4096 |
| No "decode → re-encode PNG → decode again" round trip | `asset_viewer.rs:200-224` changes to generate `RenderImage` directly |
| Cache eviction by byte budget, entry cap ≥ 2 × (visible + prefetch) | Currently a fixed 64 entries (`node_card.rs:20`); a 6-column asset grid with prefetch above and below is about 180 items and would evict repeatedly |
| Virtualize the grid, prefetch one screen above and below | Already satisfied (`home/assets.rs:119-124`) |
| Drop decode tasks that leave the visible and prefetch range | Already satisfied (`node_card.rs:126-131`) |
| Canvas picks thumbnails by zoom level | `ColorBlock` (< 0.25) does not load; `SimplifiedCard` (0.25–0.5) uses the 128 step; `Full` uses display size (`canvas/projection.rs:16`, `:422-429`) |
| Animated images in the grid show only the first frame; they play on hover or in the viewer | — |
| Video hover preview frames are extracted once and cached to disk | 10 frames per video at thumbnail size |
| Waveform peaks are computed once and cached | — |
| No new full-size decodes during scrolling and zooming | Request again 150 ms after stopping |

Overall budgets for animation and rendering are in [Common Patterns · Performance Budgets](PATTERNS.md#performance-budgets).

## Components To Be Built

| Component | Usage | Depends on |
| --- | --- | --- |
| MediaFrame | A single media frame: ratio, fit, neutral background, checkerboard, loading / error / generation states, badges | `ThumbnailCache` |
| MediaCard | Grid card: MediaFrame + name + metadata + selection | MediaFrame |
| MediaGrid | Virtualized grid / equal-height rows / list views and three density steps | `uniform_list`, `list` |
| MediaViewer | Full-screen viewer: opening transition, zoom and pan, filmstrip, info column, compare | MediaFrame |
| CompareView | Side-by-side and slider comparison | — |
| GenerationFrame | Generation placeholder and seven states | MediaFrame, Shimmer, GenerativeArt |
| VideoPlayer | Video display, control bar, hover preview | Playback interface ([Playback Backends](#playback-backends)) |
| Waveform, AudioPlayer, MiniPlayer | Waveform, playback controls, cross-page mini player | Playback interface |
| AttachmentChip | Attachments in inputs and messages: 56 thumbnail for images, type icon for other files | MediaFrame |
| MediaInfo | Metadata and generation provenance | Kit `DescriptionList` |

Interfaces are in [Component Interfaces · Media](COMPONENTS.md#media).
