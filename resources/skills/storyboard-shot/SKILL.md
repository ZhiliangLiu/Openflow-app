---
name: storyboard-shot
description: 'Break scripts into shot tables, define framing, camera movement, and continuity, and materialize shot generation nodes.'
metadata:
  version: "2.0.0"
  displayName: Storyboard and shot design
  author: Openflow
---

# Storyboard & Shot Design

## Scope

Use for converting confirmed scripts into structured shot tables under `docs/*.md` and translating approved shots into `canvases/<canvas>/nodes/*.xml` generation nodes.

## Rules

1. Read `protocol/doc`, `protocol/gen-node`, and `protocol/mentions` before writing files. Run `semantic_query` to verify all referenced entity and doc IDs.
2. Required columns per shot in `docs/*.md`:
   - Shot ID, duration, shot size, camera angle, camera movement, visible action, dialogue/audio cue, referenced assets (`@{...}`).
3. Continuity checks:
   - Maintain screen direction (180-degree line), character wardrobe/prop state, lighting direction, and spatial landmarks across adjacent shots.
   - Specify exact entry/exit framing when cutting between wide, medium, and close-up shots.
4. Separation of concerns:
   - Keep camera position, focal length, and cut points in the storyboard and shot nodes, not in the base script.
   - Reference confirmed entities via `@{id}` or `@{id/variant}` instead of duplicating appearance paragraphs across every shot.
5. Wait for user confirmation of the shot table before generating keyframe or video batches.

## Default Templates

If the user attached one or more templates via `@template:` (present as `<template>` blocks), follow the user-provided template(s). Otherwise load the applicable default template(s) via `read_template`:

- Scene script drafting: `doc/script-scene`
- Storyboard shot table: `doc/storyboard-table`
- Cinematic lighting fragment: `lighting/cinematic-mood`
