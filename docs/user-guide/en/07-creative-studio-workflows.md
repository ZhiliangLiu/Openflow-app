# Creative Studio Workflows

This chapter explains how to open the Creative Studio drawer dock inside a project workspace and run end-to-end production workflows across its eight specialized drawers, from rough-cut assembly and multi-take triage to matrix parameter shoots, entity visual bibles, audio-first timing, staleness cascades, reusable subgraph recipes, and script-to-canvas sync.

## Opening Creative Studio

Choose `More` → `Creative Studio` in the workspace. The same panel stays open as you switch workflows, and the header names the active drawer. When the window is compact, opening the drawer collapses the left panel so the canvas keeps at least 420 px; the left panel returns when you close the drawer or widen the window again.

- Press `Cmd+Shift+S` on macOS or `Ctrl+Shift+S` on Windows and Linux to toggle the Creative Studio dock.
- Select any of the eight drawer tabs along the top of the dock to switch workflows.
- Press `Esc` to close the inline prompt overlay or dismiss active drawer focus.

### Inline Canvas Prompt

When one or more unlocked nodes are selected on the canvas, press `Cmd+K` (macOS) or `Ctrl+K` (Windows/Linux) inside the workspace to open the inline AI edit bar (`Edit selected nodes with AI (Cmd/Ctrl+K)…`).

- The bar displays the count of selected nodes (for example, `3 nodes`) and respects locked nodes (`Protected by lock — skipped in cascade run`).
- If every selected node is locked, Openflow reports that all selected nodes are locked and protected from edits.
- If no nodes are selected, select at least one unlocked canvas node before issuing an edit instruction.

### Drawer Overview

| Drawer | Primary Purpose | Key Outputs |
| --- | --- | --- |
| **Rough-Cut & Animatic Strip** | Project ordered shots onto a linear timeline, inspect cut boundaries, render MP4 previews, and export to external NLEs | MP4 preview, `.otio`, `.fcpxml`, CapCut `.json` |
| **Synced Take Triage** | Review up to four takes side by side with mouse and keyboard triage, Regional Markup Fix, and continuity checks | Adopted take, shortlisted/rejected statuses, regional fix prompts |
| **Matrix Shoot** | Sweep up to 24 combinations across model, prompt suffix, seed, and parameter axes under budget guardrails | Parallel batch generation runs |
| **Entity Visual Bible** | Audit every entity and variant across all shots in a unified contact sheet, check continuity, and access the voice binding entry (no voice source configured yet) | Continuity reports, entity voice bindings |
| **Audio-First Timing & SRT** | Extract script dialogue, compute shot target durations, write placeholder WAVs, and export subtitles | Scratch `.wav` tracks, `.srt` subtitle files |
| **Staleness & Cascade** | Diagnose why downstream nodes are stale and rerun unlocked stale nodes in dependency order | Updated downstream takes while preserving locked nodes |
| **Subgraph Recipes** | Save and instantiate reusable parameterized node subgraphs onto the canvas | Atomic multi-node subgraphs with preserved wiring |
| **Script-Canvas Sync** | Maintain a reverse index from script sections to canvas shot nodes that reference them | Linked shot highlights and focus chips |

---

## 1. Rough-Cut & Animatic Strip

The **Rough-Cut & Animatic Strip** drawer projects your ordered shot nodes onto a sequential timeline so you can verify pacing, cut transitions, and video coverage before exporting to an external editor.

![Rough-Cut and Animatic Strip drawer in Creative Studio](../assets/screenshots/en/creative-studio-rough-cut.png)

Use the shot names in the strip to identify the clips on either side of a cut.

### Timeline Clip Projection

Each shot on the strip is tagged with its current source media type:

| Source Tag | Meaning |
| --- | --- |
| **Video** (`AdoptedVideo`) | Shot has an adopted video clip. |
| **Animatic** (`AnimaticKeyframe`) | Shot uses an adopted still image or storyboard keyframe held for the shot's target duration. |
| **Placeholder** (`Placeholder`) | Shot has no adopted media yet and reserves its target duration on the strip. |

The header summary bar displays the total shot count, total sequence duration, and video coverage percentage (`{shots} shots · {duration} · {coverage} video`). Click **Focus** on any clip to center and select its corresponding node on the canvas.

### Cut-Point Inspector (`#last` vs `#first`)

To check visual continuity across edits:

1. Select a cut button (`Cut 1`, `Cut 2`, and so on) between adjacent shots.
2. Open the **Cut-Point Inspector (#last vs #first)** section to compare the outgoing shot's final frame (`#last`) directly against the incoming shot's opening frame (`#first`).
3. Click **Focus** on either side to jump back to the shot node if you need to adjust framing, lighting, or motion continuity.

### Rendering an MP4 Preview

Click **Render MP4 Preview** to assemble the projected timeline into a playable local MP4 file using FFmpeg. When rendering completes, the drawer displays `Preview ready: <path>` with the generated file path. If FFmpeg is not installed on your system, Openflow prompts you to install or configure it before rendering.

### Exporting to External NLEs

Export the timeline structure directly from the drawer toolbar into any of three supported interchange formats:

- **Export OpenTimelineIO (.otio)** — Industry-standard editorial interchange for DaVinci Resolve, Nuke Studio, and OTIO-compatible pipelines.
- **Export FCPXML 1.10 (.fcpxml)** — Native timeline interchange for Final Cut Pro and compatible editors.
- **Export CapCut / Jianying Draft (.json)** — Draft project export for CapCut and Jianying.

---

## 2. Synced Take Triage

The **Synced Take Triage** drawer opens a multi-take lightbox for comparing up to four generated takes of a node at once, triaging them with single-key shortcuts, annotating regional issues, and running visual continuity checks.

![Synced Take Triage lightbox and Regional Markup Fix controls](../assets/screenshots/en/creative-studio-lightbox.png)

The rough-cut timeline and take cards show thumbnails of project images or video posters when available. Choose `Open Preview…` on a take card to inspect the media. The active take's preview shows a numbered 3×3 grid overlay with the selected region highlighted.

### Take Statuses and Keyboard Triage

Each take carries one of four statuses: **Pending**, **Shortlisted**, **Rejected**, or **Adopted**. Use the keyboard shortcuts listed in the lightbox footer to triage without reaching for the mouse, or use the shortlist and reject buttons on each take card:

| Key | Action |
| --- | --- |
| `1` – `4` | Focus take slot 1 through 4 |
| `S` | Toggle **Shortlisted** status on the active take |
| `X` | Mark the active take as **Rejected** |
| `Enter` | **Adopt** the active take onto the node |
| `Space` | Open the active take in the media viewer |
| `,` / `.` | Step backward or forward one frame |

Each card shows its status badges and the full annotation count; hover a shortened title for the complete text. You can click **Adopt** directly on a take card, or use the shortlist and reject icon buttons beside it. If the target node is locked, unlock it before adopting a new take.

### Regional Markup Fix

When a take is close to final but has a localized defect, use **Regional Markup Fix** to target the exact area for regeneration:

1. Focus the take you want to annotate.
2. Select the target frame region on the numbered 3×3 grid overlay over the active take preview or with the zone buttons below it (each button is labeled `Row {row} · Column {col}`; the selected zone is summarized above as `Grid zone: row {row}, column {col}`), which maps to a normalized bounding box on the frame.
3. Choose an annotation category:
   - `Anatomy` — Hands, limbs, posture, or proportions
   - `Wardrobe` — Clothing, accessories, or prop continuity
   - `FaceDrift` — Facial identity drift away from the entity reference
   - `Lighting` — Exposure, shadow direction, or color temperature mismatch
   - `Composition` — Framing, headroom, or subject placement
   - `Motion` — Unnatural movement, jitter, or camera drift
   - `Artifact` — Rendering glitches, warping, or compression artifacts
   - `Other` — Any other localized issue
4. Enter a concise note in `Describe what to fix in the selected region…` and click **Pin Issue**. The take card updates its annotation badge (`{count} annotations`).
5. Click **Send Fix to Assistant** to compile your pinned regions, timestamps, and categories into a targeted local-fix instruction for the AI assistant.

### Visual Continuity Checks

Click **Check Continuity** inside the triage drawer to run the **Visual Continuity Linter** against the active take and its referenced entities. Openflow reports either `Continuity passed` or `{count} continuity warnings` (such as facial drift or wardrobe mismatch) so you can catch inconsistencies before adopting a take.

---

## 3. Matrix Shoot

The **Matrix Shoot** drawer runs systematic parameter sweeps across a grid of up to **24 cells** so you can compare models, prompt variations, seeds, and parameters in parallel while staying inside your budget.

![Matrix Shoot parameter grid and budget guardrails](../assets/screenshots/en/creative-studio-matrix-shoot.png)

Compare the model and prompt suffix across rows, then check the seed and parameter badges to see how the combinations differ.

Each new plan starts with every row selected. Use the **Select all** checkbox to toggle rows or **Clear selection** to clear them in one click. As you scroll, the fixed footer shows the selected count, estimated cost and dispatch action.

### Configuring Sweep Axes

Combine axes to build your test matrix (maximum 24 total cells):

| Axis | Purpose |
| --- | --- |
| **Model** | Compare multiple image or video models on the same base prompt. |
| **PromptSuffix** | Append stylistic, lighting, or camera modifiers across columns or rows. |
| **Seed** | Test multiple deterministic seeds to isolate composition variance. |
| **Parameter** | Sweep a named provider parameter (such as guidance scale, motion strength, or aspect ratio). |

### Budget Guardrails and Parallel Dispatch

Before launching a batch, Openflow calculates the **Estimated total** (`{total} · {cells} cells`) and compares it against your **Budget Guardrails** (`Projected {projected} / {cap}`):

- If the planned batch exceeds the per-run soft cap, Openflow displays `Planned run exceeds per-run soft budget cap`.
- If cumulative spend would exceed the project soft cap, Openflow displays `Projected spend exceeds project soft budget cap`.
- When a hard cap blocks execution, the dispatch button switches to **Blocked: exceeds budget cap**. Reduce the number of cells or adjust your budget cap before proceeding.
- When within budget, click **Dispatch Matrix Shoot** to execute the selected cells in parallel and inspect the outputs in **Synced Take Triage**.

---

## 4. Entity Visual Bible

The **Entity Visual Bible** drawer aggregates every entity and variant defined in your project into a single contact sheet so you can verify visual consistency across scenes.

![Entity Visual Bible contact sheet drawer in Creative Studio](../assets/screenshots/en/creative-studio-contact-sheet.png)

- **Contact sheet**. Compare the adopted image or video poster for each shot that references the entity. If no preview is available, use the path and shot name to identify the source.
- **Locate**: Click **Locate** on any entity or shot reference to jump straight to that node on the canvas.

- **Entity Voice Binding**: No voice source is configured in this build, so **Bind Default Voice** is disabled with an explanation. When a voice catalog is available, this will assign a default speech voice to a character entity and carry it into **Audio-First Timing & SRT**.

---

## 5. Audio-First Timing & SRT

The **Audio-First Timing & SRT** drawer drives shot durations from spoken dialogue instead of guessing clip lengths before generating video.

![Audio-First Timing and SRT drawer in Creative Studio](../assets/screenshots/en/creative-studio-audio-first.png)

### Workflow

1. **Extract Dialogue**: Openflow parses dialogue lines from your project script and maps them to shots, showing a header summary (`{lines} dialogue lines · {shots} shots`) and per-shot summaries (`{lines} lines · target {duration}`).
2. **Bind Character Voices**: The **Entity Voice Binding** area lists each speaker. No voice source is configured in this build, so the bind buttons are disabled with an explanation; you can continue with timing estimates and subtitle export.
3. **Review Duration Estimates**: Each shot displays whether its target duration is **Estimated** (calculated from speaking rate) or **Measured** (calculated from actual synthesized audio length).
4. Choose **Write Placeholder WAVs** to create temporary timing tracks. Check the number of tracks written, then review each shot’s **Estimated** or **Measured** timing.
5. **Preview and Export Subtitles**: Inspect the generated timecodes in the scrollable **SRT Preview** box (use the copy icon to copy the SRT), then click **Export SRT** to save a standard `.srt` subtitle file for your NLE or delivery pipeline.

---

## 6. Staleness & Cascade

When you edit an entity, upstream asset, prompt, or parameter, downstream generation nodes can fall out of sync. The **Staleness & Cascade** drawer surfaces every affected node and explains why it is stale.

![Staleness and Cascade diagnostics drawer in Creative Studio](../assets/screenshots/en/creative-studio-staleness.png)

### Root-Cause Diagnostics

If all nodes are current, the drawer displays `All generation nodes are up to date`. When stale nodes exist, the summary shows `{count} stale nodes detected`. Each node card uses a readable name with the raw ID as secondary monospace text and expands every localized change cause:

| Staleness Cause | Description |
| --- | --- |
| **Upstream symbol changed** | A referenced entity, variant, or upstream node was modified after this node's last adopted take. |
| **Prompt text changed since last adoption** | The node's prompt text was edited after its active take was adopted. |
| **Generation parameters changed** | Model, seed, aspect ratio, or other generation parameters changed since the last adoption. |

Referenced media changes, missing outputs, unverified outputs, and pending media facts are also listed as individual causes.

### Cascade Rerun and Lock Protection

- Click **Locate** on any stale node to inspect it on the canvas.
- Nodes marked as locked display `Protected by lock — skipped in cascade run` and remain untouched during batch reruns.
- Click **Rerun Unlocked Stale Nodes** to regenerate all unlocked stale nodes in topological dependency order.

---

## 7. Subgraph Recipes

The **Subgraph Recipes** drawer lets you capture proven multi-node patterns—such as a character turnaround pipeline, multi-angle coverage rig, or style-transfer chain—and reuse them across scenes.

![Subgraph Recipes library drawer in Creative Studio](../assets/screenshots/en/creative-studio-recipes.png)

- Each saved recipe lists its structure (`{nodes} nodes · {edges} edges`) and exposed parameters. Parametrized recipes open a form from **Configure**: **Choice** parameters use a select menu, and **EntityRef** parameters pick a project entity by display name while storing its reference; recipes without parameters hide **Configure**. Required and invalid parameter errors appear under the affected field.
- If no recipes have been saved yet, the drawer displays `No saved subgraph recipes yet`.
- Click **Instantiate to Canvas** to place a fresh, atomically wired copy of the recipe onto the active canvas without manually recreating nodes or connections.

---

## 8. Script-Canvas Sync

The **Script-Canvas Sync** drawer maintains a live reverse index from segments of your script documents to the shot nodes on your canvas that reference them in `<prompt>` or `<inputs>`.

![Script-Canvas Sync drawer in Creative Studio](../assets/screenshots/en/creative-studio-script-sync.png)

- The summary bar displays the total number of indexed links (`{count} linked segments`), or `No script-to-canvas links indexed yet` if no script segments are referenced.
- Click a `Focus shot · <name>` chip on any indexed segment (hover to see the raw node ID) to highlight and center its linked shot node on the canvas.
- Moving the script cursor highlights the shots on the currently open canvas that reference the current section, and selecting linked shot nodes on the canvas highlights their corresponding script segments so writers and directors stay synchronized during revisions.
- Document-side references to generation nodes are diagnosed and can be fixed from the reference popover with `Link from the shot instead`, which moves the link into the shot prompt.

---

**Navigation:** [Previous: AI Assistant, Skills, and Templates](06-ai-assistant-skills-and-templates.md) · [Index](README.md) · [Next: Pose Studio and Previz](08-pose-studio-and-previz.md)
