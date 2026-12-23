# Assemble Film

**Assemble film** joins the video shots you select on the current canvas, in shot order, into one MP4 stored inside the project.

## Opening Assemble Film

Choose `More` → `Assemble film` in the workspace, pick `Assemble film` in the **Command Palette**, or press `Cmd/Ctrl+Shift+S` (`Cmd+Shift+S` on macOS, `Ctrl+Shift+S` on Windows and Linux) to open or close the panel. When the window is narrow, opening the panel automatically collapses the left panel so the canvas keeps at least 420 px; the left panel returns when you close the panel or widen the window again.

## Shots and Order

- Only **video generation nodes** on the current canvas are shots. Image generation nodes are keyframes and are not included.
- Shot order follows `Sequence` links between shots when present; without `Sequence` links, shots are ordered left to right and then top to bottom on the canvas.
- A shot contributes its **adopted video output**. Shots without an adopted video are left out of the film and listed under `{count} shots have no video yet`.
- Each clip row has a checkbox. All clips are checked by default. Uncheck a clip to leave it out of the preview and the generated film. The selection resets when you switch projects.

The panel header shows `{clips} clips · {duration}` for the selected clips. Each clip row shows its timeline position (`#1`, `#2`), checkbox, video poster thumbnail, shot title, and duration; unchecked rows appear dimmed. Click a clip row while no preview is ready to locate the shot on the canvas. In the missing-video section, each shot shows `Not rendered yet` with `Render` and `Locate` actions: `Render` opens the node in the Inspector and runs it, and `Locate` locates the shot on the canvas so you can adopt a video for it.

## Inserting a Title Card After a Clip

Each clip row in the panel has a `More actions` overflow button with `Insert title card after`, and a small `+` affordance appears between adjacent rows for the same action. Both are keyboard reachable. Choosing it creates a `Title card` video generation node with the default title-card parameters and empty `Text on screen` on the same canvas as that clip, placed to the right of the clip without overlapping other cards. The new node is linked after the clip with a `sequence` reference; if the clip already had a successor in the sequence, that successor is re-linked to the new card so the card sits between them. Openflow selects the new node, opens it in the `Inspector` with the `Text on screen` field focused, and refreshes the film timeline. Creating the node, its canvas layout, and its sequence link to the clip is one undoable project step; re-linking an existing successor is a separate edit. If insertion fails, a toast explains the error.

Until the title card is rendered and adopted, it appears in the missing-video section like any other unrendered video shot. Its row reads `Not rendered yet` with `Render` and `Locate` actions: `Render` opens the node in the Inspector and runs it, and `Locate` locates it on the canvas. Once a take is rendered and adopted, the title card joins the film timeline and assembles with the other clips in shot order.

## Trimming Clips

Trimming changes only what the film plays. The source video file is never modified, and trims last until you switch projects, close the app, or adopt a different video for the shot.

Every selected clip row has a `Trim` button. Click it to show the `Start` and `End` points of that clip in milliseconds, measured from the beginning of the source video:

| Control | Effect |
| --- | --- |
| `−1 frame` / `+1 frame` | Moves the point by one frame at the film's frame rate |
| `−100 ms` / `+100 ms` | Moves the point by 100 ms |
| `Reset` | Restores the full clip; appears once the clip is trimmed |

At least one frame always remains. The step buttons are disabled at a limit and until the clip duration is known. The clip duration, the header total, `Preview`, and `Generate video` all use the trimmed range, and the preview and the generated film cut at the same frames.

### Removing a Duplicate Frame Between Shots

When a shot uses the last frame of the preceding clip (`#last`) as its `First frame` input, the same picture plays twice at the join. The row then shows `Trim 1 duplicate frame`; click it to cut one frame from the start of the clip. The suggestion comes from the input link, not from comparing pictures, and it is hidden when the preceding clip is unchecked or its end is trimmed.

### Freeze-Padded Clips

If a clip's picture ends before its declared duration, for example because its audio is longer, the film holds the last picture until the clip ends. When Openflow has already read the clip's frame times, the row shows `Freeze-padded +{milliseconds} ms`. Trim the `End` point to shorten or remove the held picture.

## Previewing Selected Clips

Check single shots and [seams](04-canvas-and-generation.md#seam-inspection) first, then use the preview to judge the whole episode (see [the three review tiers](06-ai-assistant-skills-and-templates.md#standalone-creative-skills)).

Click `Preview` to render the selected clips, in shot order, into one temporary low-resolution video and play it in a single player above the clip list. Openflow reuses a cached preview when the selected clips, their order, their trims, and the clip files have not changed, so repeated previews start immediately; the cache keeps the three most recently used previews in the app data cache and does not add files to the project.

While a preview is being prepared, the preview area dims the first clip's poster and shows a determinate progress bar with `Preparing preview {percent}` and `Cancel`. Click `Cancel` to stop preparing and return to idle. Cached previews skip this step.

When the preview is ready, the player fits the film's aspect ratio inside the panel and shows one timeline with boundary ticks for every clip. The caption below reads `Clip {index} of {count} · {title}` and updates as playback reaches the next clip; the playing clip is highlighted with an accent edge and background in the clip list, and the list scrolls to keep it visible. Click a selected clip row to seek to that clip's start without changing its checkbox selection. Clicking a row while no preview is ready locates the shot on the canvas.

If you change the clip selection, order, or trims while a preview is ready, the current preview continues playing and a non-blocking `Clips changed` banner appears with a `Regenerate preview` button; Openflow does not regenerate the preview automatically. Click `Regenerate preview` to render the current clips; if no clips are selected, this returns to idle. If you change the selection or a trim while a preview is still being prepared, Openflow cancels preparation and returns to idle. While previewing, the button reads `Stop preview`; closing the panel, stopping playback, switching projects, or starting `Generate video` cancels any in-flight render and removes the preview.

Preview rendering uses the same FFmpeg pipeline as `Generate video`. If FFmpeg is unavailable, Openflow falls back to playing the selected clips one by one in separate players, in full and without trims, and shows the alert `Install or set FFmpeg in Settings for seamless preview` with an `Open settings` button. If preview rendering fails for another reason, the preview area shows a localized error with `Retry`. Preview playback uses the native in-app player. Native in-app video playback is supported on macOS and Linux (GStreamer 1.20+) and is unavailable on Windows; on Windows, `Preview` shows the player's playback error alert. `Generate video` does not require playback support.

## Assembling the Film

1. Check or uncheck clips to choose which clips to include. The header counts only the selected clips and sums their durations.
2. Optionally click `Preview` to review the selected clips in order.
3. Click `Generate video`. Openflow renders only the selected clips, in shot order. Both `Preview` and `Generate video` are disabled when no clips are selected; `Generate video` is also disabled while a render is running.
4. While rendering, the panel shows an indeterminate progress bar labelled `Rendering film…`, the button shows progress, and `Cancel` stops the render.
5. When rendering finishes, Openflow saves the MP4 at `media/outputs/<project-name>-<YYYYMMDD-HHMMSS>.mp4`, opens it in the **Media viewer**, and shows a success toast with a `Show in Finder` action.

The film uses the project's resolution and aspect ratio. The resolution sets the short side, so `1080p` produces 1920×1080 at `16:9`, 1080×1920 at `9:16`, and 1080×1080 at `1:1`. Clips with another shape are fitted inside the frame with black bars.

If the duration of a clip cannot be read, the film is not rendered and Openflow shows `Could not read the media file information. Check that the file is accessible and try again.`

The project name is sanitized for use as a file name; if it contains no usable characters, the file name uses `film` instead. If a file with that name already exists, a numeric suffix such as `-2` is appended before `.mp4`. Rendering and preview preparation require FFmpeg and FFprobe. Openflow uses FFmpeg and FFprobe from your system PATH and, on macOS, also from `/opt/homebrew/bin`, `/usr/local/bin`, and `/opt/local/bin`; if either tool is not found, `Generate video` stops with an `FFmpeg was not found` message, and `Preview` falls back to clip-by-clip playback with the `Install or set FFmpeg in Settings for seamless preview` alert and `Open settings` button. Cached previews still play when FFmpeg is unavailable.

### Exporting Subtitles

Click `Export Subtitles (.srt)` to save the dialogue of the selected clips next to the film, as `media/outputs/<project>-<timestamp>.srt`. A message shows the path. Lines come from the storyboard row with the same node ID (`speaker: line`, or quoted text) in the project's `docs/` folder; a clip without a row uses the dialogue in its video prompt. Sound notes are left out.

Timing follows the trimmed clips and row durations and is an estimate, so check it against the film. If no dialogue is found, no file is written. If a clip's duration is unknown, reading it requires FFmpeg.

If the current canvas has no video generation nodes, the panel shows the empty state `No video shots yet`.

---

**Navigation:** [Previous: AI Assistant, Skills, and Templates](06-ai-assistant-skills-and-templates.md) · [Index](README.md) · [Next: Assets and Media Viewer](09-assets-and-media-viewer.md)
