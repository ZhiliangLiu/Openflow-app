# Creative Studio Workflows

This chapter explains how to open the Creative Studio drawer dock inside a project workspace and run end-to-end production workflows across its eight specialized drawers, from rough-cut assembly and multi-take triage to matrix parameter shoots, entity visual bibles, audio-first timing, staleness cascades, reusable subgraph recipes, and script-to-canvas sync.

## Opening Creative Studio

Creative Studio docks inside the active project workspace so you can review, triage, budget, and export shots without leaving the canvas.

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
| **Synced Take Triage** | Review up to four takes side by side with synchronized playback, keyboard triage, Pin-to-Fix markup, and continuity checks | Adopted take, shortlisted/rejected statuses, regional fix prompts |
| **Matrix Shoot** | Sweep up to 24 combinations across model, prompt suffix, seed, and parameter axes under budget guardrails | Parallel batch generation runs |
| **Entity Visual Bible** | Audit every entity and variant across all shots in a unified contact sheet, check continuity, and bind default voices | Continuity reports, entity voice bindings |
| **Audio-First Timing & SRT** | Extract script dialogue, bind character voices, compute shot target durations, synthesize scratch WAVs, and export subtitles | Scratch `.wav` tracks, `.srt` subtitle files |
| **Staleness & Cascade** | Diagnose why downstream nodes are stale and rerun unlocked stale nodes in dependency order | Updated downstream takes while preserving locked nodes |
| **Subgraph Recipes** | Save and instantiate reusable parameterized node subgraphs onto the canvas | Atomic multi-node subgraphs with preserved wiring |
| **Script-Canvas Sync** | Maintain a bidirectional index between script segments and canvas shot nodes | Direct jump links between script lines and shot nodes |

---

## 1. Rough-Cut & Animatic Strip

The **Rough-Cut & Animatic Strip** drawer projects your ordered shot nodes onto a sequential timeline so you can verify pacing, cut transitions, and video coverage before exporting to an external editor.

> **[Screenshot Placeholder: `creative-studio-rough-cut`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/creative-studio-rough-cut.png`
> - **Capture method:** `Live app capture`
> - **What to show:** Creative Studio docked at the bottom of a project workspace with the Rough-Cut & Animatic Strip drawer open, displaying a sequence of Video, Animatic, and Placeholder clips, the Cut-Point Inspector (#last vs #first) panel, summary metrics (shot count, total duration, video coverage), and the MP4 preview and NLE export buttons.
> - **Replace this block with:** `![Rough-Cut and Animatic Strip drawer in Creative Studio](../assets/screenshots/en/creative-studio-rough-cut.png)`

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

> **[Screenshot Placeholder: `creative-studio-lightbox`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/creative-studio-lightbox.png`
> - **Capture method:** `Live app capture`
> - **What to show:** Synced Take Triage lightbox drawer displaying multiple candidate takes with Adopted, Shortlisted, Rejected, and Pending status badges, the Pin-to-Fix Regional Markup controls with a selected grid zone, the Check Continuity button and result indicator, and the keyboard shortcut footer bar.
> - **Replace this block with:** `![Synced Take Triage lightbox and Pin-to-Fix controls](../assets/screenshots/en/creative-studio-lightbox.png)`

### Take Statuses and Keyboard Triage

Each take carries one of four statuses: **Pending**, **Shortlisted**, **Rejected**, or **Adopted**. Use the keyboard shortcuts listed in the lightbox footer to triage without reaching for the mouse:

| Key | Action |
| --- | --- |
| `1` – `4` | Focus take slot 1 through 4 |
| `S` | Toggle **Shortlisted** status on the active take |
| `X` | Mark the active take as **Rejected** |
| `Enter` | **Adopt** the active take onto the node |
| `Space` | Toggle synchronized playback across takes |
| `,` / `.` | Step backward or forward one frame |

You can also click **Adopt** directly on a take card. If the target node is locked, unlock it before adopting a new take.

### Pin-to-Fix Regional Markup

When a take is close to final but has a localized defect, use **Pin-to-Fix Regional Markup** to target the exact area for regeneration:

1. Focus the take you want to annotate.
2. Select the target frame region using the grid zone selector (`Grid Zone (col, row)`), which maps to a normalized bounding box on the frame.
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
5. Click **Send Fix to Agent** to compile your pinned regions, timestamps, and categories into a targeted local-fix instruction for the AI assistant.

### Visual Continuity Checks

Click **Check Continuity** inside the triage drawer to run the **Visual Continuity Linter** against the active take and its referenced entities. Openflow reports either `Continuity passed` or `{count} continuity warnings` (such as facial drift or wardrobe mismatch) so you can catch inconsistencies before adopting a take.

---

## 3. Matrix Shoot

The **Matrix Shoot** drawer runs systematic parameter sweeps across a grid of up to **24 cells** so you can compare models, prompt variations, seeds, and parameters in parallel while staying inside your budget.

> **[Screenshot Placeholder: `creative-studio-matrix-shoot`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/creative-studio-matrix-shoot.png`
> - **Capture method:** `Live app capture`
> - **What to show:** Matrix Shoot drawer showing configured sweep axes, the resulting grid of cells, Estimated total and Projected spend against the budget cap, Budget Guardrails warning banner, and the Dispatch Matrix Shoot button.
> - **Replace this block with:** `![Matrix Shoot parameter grid and budget guardrails](../assets/screenshots/en/creative-studio-matrix-shoot.png)`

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
- When within budget, click **Dispatch Matrix Shoot** to execute all cells in parallel and inspect the outputs in **Synced Take Triage**.

---

## 4. Entity Visual Bible

The **Entity Visual Bible** drawer aggregates every entity and variant defined in your project into a single contact sheet so you can verify visual consistency across scenes.

- **Contact Sheet Grid**: Displays each entity with its shot count (`{name} · {count} shots`) and lock state (**Locked** when protected from cascade edits).
- **Locate**: Click **Locate** on any entity or shot reference to jump straight to that node on the canvas.
- **Continuity Audit**: Click **Check** on an entity row to run continuity verification across all shots referencing that entity.
- **Entity Voice Binding**: Click **Bind Default Voice** to associate a default speech voice with a character entity. The binding carries directly into **Audio-First Timing & SRT** so every line spoken by that character uses a consistent voice.

---

## 5. Audio-First Timing & SRT

The **Audio-First Timing & SRT** drawer drives shot durations from spoken dialogue instead of guessing clip lengths before generating video.

> **[Screenshot Placeholder: `creative-studio-audio-first`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/creative-studio-audio-first.png`
> - **Capture method:** `Live app capture`
> - **What to show:** Audio-First Timing & SRT drawer showing extracted dialogue lines grouped by shot with Measured vs Estimated duration badges, Entity Voice Binding assignments, Generate Scratch WAVs and Export SRT action buttons, and the SRT Preview panel.
> - **Replace this block with:** `![Audio-First Timing and SRT drawer in Creative Studio](../assets/screenshots/en/creative-studio-audio-first.png)`

### Workflow

1. **Extract Dialogue**: Openflow parses dialogue lines from your project script and maps them to shots, showing a header summary (`{lines} dialogue lines · {shots} shots`) and per-shot summaries (`{lines} lines · target {duration}`).
2. **Bind Character Voices**: Assign voices in **Entity Voice Binding** (or from the **Entity Visual Bible**) so each speaker has a consistent vocal profile.
3. **Review Duration Estimates**: Each shot displays whether its target duration is **Estimated** (calculated from speaking rate) or **Measured** (calculated from actual synthesized audio length).
4. **Synthesize Scratch Audio**: Click **Generate Scratch WAVs** to produce temporary dialogue WAV tracks for timing checks and rough-cut assembly. When finished, the drawer confirms `{count} scratch WAV tracks ready` and switches timing badges from **Estimated** to **Measured**.
5. **Preview and Export Subtitles**: Inspect the generated timecodes in **SRT Preview**, then click **Export SRT** to save a standard `.srt` subtitle file for your NLE or delivery pipeline.

---

## 6. Staleness & Cascade

When you edit an entity, upstream asset, prompt, or parameter, downstream generation nodes can fall out of sync. The **Staleness & Cascade** drawer surfaces every affected node and explains why it is stale.

### Root-Cause Diagnostics

If all nodes are current, the drawer displays `All generation nodes are up to date`. When stale nodes exist, the summary shows `{count} stale nodes detected` alongside `{count} change reasons` per node:

| Staleness Cause | Description |
| --- | --- |
| **Upstream symbol changed** | A referenced entity, variant, or upstream node was modified after this node's last adopted take. |
| **Prompt text changed since last adoption** | The node's prompt text was edited after its active take was adopted. |
| **Generation parameters changed** | Model, seed, aspect ratio, or other generation parameters changed since the last adoption. |

### Cascade Rerun and Lock Protection

- Click **Locate** on any stale node to inspect it on the canvas.
- Nodes marked as locked display `Protected by lock — skipped in cascade run` and remain untouched during batch reruns.
- Click **Rerun Unlocked Stale Nodes** to regenerate all unlocked stale nodes in topological dependency order.

---

## 7. Subgraph Recipes

The **Subgraph Recipes** drawer lets you capture proven multi-node patterns—such as a character turnaround pipeline, multi-angle coverage rig, or style-transfer chain—and reuse them across scenes.

- Each saved recipe lists its structure (`{nodes} nodes · {edges} edges`) and exposed parameters.
- If no recipes have been saved yet, the drawer displays `No saved subgraph recipes yet`.
- Click **Instantiate to Canvas** to place a fresh, atomically wired copy of the recipe onto the active canvas without manually recreating nodes or connections.

---

## 8. Script-Canvas Sync

The **Script-Canvas Sync** drawer maintains a live bidirectional index between segments of your script documents and the shot nodes on your canvas.

- The summary bar displays the total number of indexed links (`{count} linked segments`), or `No script-to-canvas links indexed yet` if no script segments are bound.
- Click **Focus Shot** on any indexed segment to highlight and center its linked shot node on the canvas.
- Selecting linked shot nodes on the canvas highlights their corresponding script segments so writers and directors stay synchronized during revisions.

---

**Navigation:** [Previous: AI Assistant, Skills, and Templates](06-ai-assistant-skills-and-templates.md) · [Index](README.md) · [Next: Pose Studio and Previz](08-pose-studio-and-previz.md)
