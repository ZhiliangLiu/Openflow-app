# Assemble Film

**Assemble film** joins the video shots you select on the current canvas, in shot order, into one MP4 stored inside the project.

## Opening Assemble Film

Choose `More` → `Assemble film` in the workspace, pick `Assemble film` in the **Command Palette**, or press `Cmd/Ctrl+Shift+S` (`Cmd+Shift+S` on macOS, `Ctrl+Shift+S` on Windows and Linux) to open or close the panel. When the window is narrow, opening the panel automatically collapses the left panel so the canvas keeps at least 420 px; the left panel returns when you close the panel or widen the window again.

## Shots and Order

- Only **video generation nodes** on the current canvas are shots. Image generation nodes are keyframes and are not included.
- Shot order follows `Sequence` links between shots when present; without `Sequence` links, shots are ordered left to right and then top to bottom on the canvas.
- A shot contributes its **adopted video output**. Shots without an adopted video are left out of the film and listed under `{count} shots have no video yet`.
- Each clip row has a checkbox. All clips are checked by default. Uncheck a clip to leave it out of the preview and the generated film. The selection resets when you switch projects.

The panel header shows `{clips} clips · {duration}` for the selected clips. Each clip row shows its checkbox, video poster thumbnail, shot title, and duration; unchecked rows appear dimmed. Click a clip row to locate the shot on the canvas. In the missing-video section, click `Locate` beside a shot to locate it on the canvas and adopt a video for it.

## Inserting a Title Card After a Clip

Each clip row in the panel has a `More actions` overflow button with `Insert title card after`, and a small `+` affordance appears between adjacent rows for the same action. Both are keyboard reachable. Choosing it creates a `Title card` video generation node with the default title-card parameters and empty `Text on screen` on the same canvas as that clip, placed to the right of the clip without overlapping other cards. The new node is linked after the clip with a `sequence` reference; if the clip already had a successor in the sequence, that successor is re-linked to the new card so the card sits between them. Openflow selects the new node, opens it in the `Inspector` with the `Text on screen` field focused, and refreshes the film timeline. Creating the node, its canvas layout, and its sequence link to the clip is one undoable project step; re-linking an existing successor is a separate edit. If insertion fails, a toast explains the error.

Until the title card is rendered and adopted, it appears in the missing-video section like any other unrendered video shot. Its row reads `Not rendered yet` with a `Render` button that selects the node and runs it. Once a take is rendered and adopted, the title card joins the film timeline and assembles with the other clips in shot order.

## Previewing Selected Clips

Click `Preview` to play the selected clips one after another inside the panel, above the clip list, without creating a file. A caption under the player shows `Clip {index} of {count}: {title}`, and the clip that is currently playing is highlighted in the clip list. Preview playback does not loop; when a clip ends, Openflow closes its player and starts the next selected clip. After the last clip ends, the last clip stays paused at its end. Expect a short pause between clips during preview; the generated final video has no gap.

While previewing, the button reads `Stop preview`; click it to stop playback and remove the preview player. Closing the panel, switching projects, changing the clip selection, or starting a render also stops the preview. Preview playback uses the native in-app player. Native in-app video playback is supported on macOS and Linux (GStreamer 1.20+) and is unavailable on Windows; on Windows, `Preview` shows the player's playback error alert. `Generate video` does not require playback support.

## Assembling the Film

1. Check or uncheck clips to choose which clips to include. The header counts only the selected clips and sums their durations.
2. Optionally click `Preview` to review the selected clips in order.
3. Click `Generate video`. Openflow renders only the selected clips, in shot order. Both `Preview` and `Generate video` are disabled when no clips are selected; `Generate video` is also disabled while a render is running.
4. While rendering, Openflow shows progress on the button and offers `Cancel` to stop the render.
5. When rendering finishes, Openflow saves the MP4 at `media/outputs/<project-name>-<YYYYMMDD-HHMMSS>.mp4`, opens it in the **Media viewer**, and shows a success toast with a `Show in Finder` action.

The project name is sanitized for use as a file name; if it contains no usable characters, the file name uses `film` instead. If a file with that name already exists, a numeric suffix such as `-2` is appended before `.mp4`. Rendering requires FFmpeg and FFprobe. Openflow uses FFmpeg and FFprobe from your system PATH and, on macOS, also from `/opt/homebrew/bin`, `/usr/local/bin`, and `/opt/local/bin`; if either tool is not found, rendering stops with an `FFmpeg was not found` message.

If the current canvas has no video generation nodes, the panel shows the empty state `No video shots yet`.

---

**Navigation:** [Previous: AI Assistant, Skills, and Templates](06-ai-assistant-skills-and-templates.md) · [Index](README.md) · [Next: Previz](08-previz.md)
