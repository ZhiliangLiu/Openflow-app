---
name: asset-design
description: 'Extract, define, and maintain reusable project entities (character, location, prop, style, voice) and their variants in Openflow V2.'
metadata:
  version: "2.0.0"
  displayName: Asset design
  author: Openflow
---

# Asset Design

## Scope

Use for creating or updating project entities under `entities/*.xml` and reference sheet generation nodes under `nodes/*.xml` without running a full multi-episode production pipeline.

## Rules

1. Read `protocol/entity` before creating or editing `entities/*.xml`; run `semantic_query` first to avoid duplicate IDs or aliases.
2. Entity classification:
   - `character`: recurring roles (exclude one-off background extras appearing in <= 2 shots).
   - `location`: recurring physical spaces.
   - `prop`: story-critical objects whose appearance must stay consistent across shots.
   - `style`: project-wide visual style that propagates staleness when changed.
   - `voice`: speaker voice profile for audio/TTS nodes.
3. Variants:
   - Store the base appearance in `<variant id="default">`.
   - Create separate `<variant id="...">` entries for costume changes, age shifts, or damaged/state changes; describe only state deltas while keeping core identity traits fixed.
4. Reference sheet generation:
   - Character: horizontal turnaround sheet (head close-up, front full body, right-side 90° full body, back full body) or front portrait close-up.
   - Location: 3/4 wide spatial establishing view with foreground, midground, and background; no characters in frame.
   - Prop: 2x2 sheet (front, right-side 90°, back, material detail close-up).
   - Keep story-specific text, numbers, license plates, and signs identical to the script; exclude watermarks or annotation labels.
5. Confirm compute-consuming image generation batches with the user before triggering generation.
