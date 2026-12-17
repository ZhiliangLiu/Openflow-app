---
name: storyboard-shot
description: 'Break scripts into shot tables in docs/ and materialize approved shots as generation nodes on a canvas.'
metadata:
  version: "3.0.0"
  displayName: Storyboard and shot design
  author: Openflow
---

# Storyboard & Shot Design

## Scope

Use for converting confirmed scripts into structured shot tables as global Library documents under `docs/**/*.md`, and translating approved shots into generation nodes under `canvases/<canvas>/nodes/<id>.xml` on the production unit's canvas. Scripts never reference shots; image, video, and audio generation prompts never reference documents or document sections—write the needed script and storyboard content directly into the prompt.

## Rules

1. Read `protocol/doc`, `protocol/gen-node`, and `protocol/mentions` before writing files. Run `semantic_query` to verify referenced entity and document IDs; pass `canvas` when checking nodes on a production-unit canvas.
2. Write the shot table as a Markdown document under `docs/` with required front matter (`id`, `kind: storyboard` or the script's document, `name`). Required columns per shot:
   - Shot ID, duration, shot size, camera angle, camera movement, visible action, dialogue/audio cue, referenced assets (`@{...}`).
3. Shot prompts: image, video, and audio generation prompts never reference scripts, storyboards, or other documents. Write the shot's action, dialogue, and continuity notes directly into its `<prompt>`. Document references belong in text generation nodes only; never write a shot reference into a document.
4. Continuity checks:
   - Maintain screen direction (180-degree line), character wardrobe/prop state, lighting direction, and spatial landmarks across adjacent shots.
   - Specify exact entry/exit framing when cutting between wide, medium, and close-up shots.
5. Separation of concerns:
   - Keep camera position, focal length, and cut points in the storyboard and shot nodes, not in the base script.
   - Reference confirmed Library entities via `@{id}` or `@{id/variant}` instead of duplicating appearance paragraphs across every shot.
6. Materialize each approved shot as a generation node XML file under `canvases/<canvas>/nodes/<id>.xml` on its production-unit canvas; one file is one card. Keep its prompt and `<inputs>` self-contained; avoid copying node IDs to another canvas (promote results into an entity variant instead).
7. Wait for user confirmation of the shot table before generating keyframe or video batches.

## Default Templates

If the user attached one or more templates via `@template:` (present as `<template>` blocks), follow the user-provided template(s). Otherwise load the applicable default template(s) via `read_template`:

- Scene script drafting: `doc/script-scene`
- Storyboard shot table: `doc/storyboard-table`
- Cinematic lighting fragment: `lighting/cinematic-mood`
