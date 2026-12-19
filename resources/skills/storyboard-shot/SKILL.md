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
3. Shot prompts: image, video, and audio generation prompts never reference scripts, storyboards, or other documents. Write the shot's action, dialogue, and continuity notes directly into its `<prompt>`. Document references belong in text generation nodes only; never write a shot reference into a document. A prompt-only edit or prompt-help proposal changes only prompt text; it never rewrites the approved storyboard, creates a new node, generates, or retries.
4. Continuity and state:
   - Before drafting, read the relevant script/storyboard, previous events, current and next beats, and the last relevant appearances even if nonadjacent. Use the `narrative-continuity` skill when shots cross scenes, revisit nonadjacent characters or props, use flashbacks, or follow approved changes; track persistent versus temporary states and handle actual footage versus intent conflicts instead of assuming intent happened.
   - When a shot follows a cut, reverse angle, or handover, use the `shot-continuity` skill to match screen direction (180-degree line), camera motion, pose, handover/contact state, wardrobe and prop state, lighting direction, landmarks, and exact entry/exit framing. When adopted opening images or previous clips exist, inspect actual frames with the `video-analysis` skill before fixing the handover state; never assume `#last` is crisp. Keep camera motion, performance and gaze, and action as separate tracks.
   - If the shot contains people, use the `performance-direction` skill for expressions, gaze, and dialogue reactions and the `motion-design` skill for weight, contact, and object motion when those need detailed direction. Use the `cinematography`, `spatial-composition`, or `character-blocking` skill only when framing, scale, or staging is being designed. These are direct conditional loads, not prerequisites for reading this skill.
5. Separation of concerns:
   - Keep camera position, focal length, and cut points in the storyboard and shot nodes, not in the base script.
   - Reference confirmed Library entities via `@{id}` or `@{id/variant}` instead of duplicating appearance paragraphs across every shot. Use the `reference-binding` skill when choosing selectors or input roles for a prompt.
6. Materialize each approved shot as a generation node XML file under `canvases/<canvas>/nodes/<id>.xml` on its production-unit canvas; one file is one card. Keep its prompt and `<inputs>` self-contained; avoid copying node IDs to another canvas (promote results into an entity variant instead).
7. Wait for user confirmation of the shot table before generating keyframe or video batches. Any generation or extra retry consumes compute and needs explicit authorization; check actual generated frames with the `visual-review` skill before acceptance.

## Default Templates

If the user attached one or more templates via `@template:` (present as `<template>` blocks), follow the user-provided template(s). Otherwise load the applicable default template(s) via `read_template`:

- Scene script drafting: `doc/script-scene`
- Storyboard shot table: `doc/storyboard-table`
- Cinematic lighting fragment: `lighting/cinematic-mood`

## Pitfalls

- Writing shots from the immediate previous shot alone and missing an earlier nonadjacent state change.
- Letting a generation prompt reference the script or storyboard document instead of writing the needed action, dialogue, and continuity text into the prompt.
- Fixing a handover pose by guesswork instead of inspecting actual adopted frames, or assuming the video tail `#last` is crisp.
- Copying node IDs across canvases instead of promoting results into an entity variant.
- Mixing camera, performance, and action into one instruction or generating keyframes before the shot table is confirmed.

## Checks

- [ ] Relevant script/storyboard, previous events, current and next beats, and last relevant appearances were read.
- [ ] Each shot row includes the required columns (shot ID, duration, shot size, camera angle, camera movement, visible action, dialogue/audio cue, referenced assets); dialogue stays in its original language.
- [ ] Continuity state, entry/exit framing, and handover/contact facts are explicit and match adjacent shots.
- [ ] Generation prompts are self-contained, reference only confirmed Library entities and same-canvas nodes, and contain no document references.
- [ ] The shot table is confirmed and compute authorization is explicit before keyframe or video batches.
