# Assemble Film

**Assemble film** joins every video shot on the current canvas, in shot order, into one MP4 stored inside the project.

## Opening Assemble Film

Choose `More` → `Assemble film` in the workspace, pick `Assemble film` in the **Command Palette**, or press `Cmd/Ctrl+Shift+S` (`Cmd+Shift+S` on macOS, `Ctrl+Shift+S` on Windows and Linux) to open or close the panel. When the window is narrow, opening the panel automatically collapses the left panel so the canvas keeps at least 420 px; the left panel returns when you close the panel or widen the window again.

## Shots and Order

- Only **video generation nodes** on the current canvas are shots. Image generation nodes are keyframes and are not included.
- Shot order follows `Sequence` links between shots when present; without `Sequence` links, shots are ordered left to right and then top to bottom on the canvas.
- A shot contributes its **adopted video output**. Shots without an adopted video are left out of the film and listed under `{count} shots have no video yet`.

The panel header shows `{clips} clips · {duration}`. Each clip row shows its video poster thumbnail, shot title, and duration. Click a clip row to locate the shot on the canvas. In the missing-video section, click `Locate` beside a shot to locate it on the canvas and adopt a video for it.

## Assembling the Film

1. Review the ordered clip list and any shots listed under `{count} shots have no video yet`.
2. Click `Assemble film`. The button is disabled when there are no clips or while a render is running.
3. While rendering, Openflow shows progress on the button and offers `Cancel` to stop the render.
4. When rendering finishes, Openflow saves the MP4 at `media/outputs/<project-name>-<YYYYMMDD-HHMMSS>.mp4`, opens it in the **Media viewer**, and shows a success toast with a `Show in Finder` action.

The project name is sanitized for use as a file name; if it contains no usable characters, the file name uses `film` instead. If a file with that name already exists, a numeric suffix such as `-2` is appended before `.mp4`. Rendering requires FFmpeg and FFprobe. Openflow uses FFmpeg and FFprobe from your system PATH and, on macOS, also from `/opt/homebrew/bin`, `/usr/local/bin`, and `/opt/local/bin`; if either tool is not found, rendering stops with an `FFmpeg was not found` message.

If the current canvas has no video generation nodes, the panel shows the empty state `No video shots yet`.

---

**Navigation:** [Previous: AI Assistant, Skills, and Templates](06-ai-assistant-skills-and-templates.md) · [Index](README.md) · [Next: Previz](08-previz.md)
