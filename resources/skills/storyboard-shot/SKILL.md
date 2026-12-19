---
name: storyboard-shot
description: 'Break scripts into shot tables in docs/ and materialize approved shots as generation nodes on a canvas.'
metadata:
  version: "3.0.0"
  displayName: Storyboard and shot design
  author: Openflow
---

# Storyboard & Shot Design

Use for converting confirmed scripts into structured shot tables as global Library documents under `docs/**/*.md`, and translating approved shots into generation nodes under `canvases/<canvas>/nodes/<id>.xml` on the production unit's canvas. Scripts never reference shots; image, video and audio generation prompts never reference documents or sections — write needed script and storyboard content directly into the prompt.

## Rules

1. Read `protocol/doc`, `protocol/gen-node` and `protocol/mentions` before writing files. Run `semantic_query` to verify referenced entity/document IDs; pass `canvas` when checking nodes on a production-unit canvas.
2. Write the shot table as Markdown under `docs/` with required front matter (`id`, `kind: storyboard` or the script's document, `name`). Required columns per shot: shot ID, duration, shot size, camera angle, camera movement, visible action, dialogue/audio cue, referenced assets (`@{...}`). Keep dialogue in its original language.
3. Write the shot's action, dialogue and continuity notes directly into `<prompt>`; document references belong in text generation nodes only, and never write a shot reference into a document. A prompt-only edit or prompt-help proposal changes only prompt text — it never rewrites the approved storyboard, creates a node, generates or retries.
4. Continuity and state: read the relevant script/storyboard, previous events, current and next beats and last relevant appearances even if nonadjacent. Use `narrative-continuity` when shots cross scenes, revisit nonadjacent characters/props, use flashbacks or follow approved changes; track persistent versus temporary states and actual footage versus intent. Use `shot-continuity` when a shot follows a cut, reverse angle or handover to match screen direction, camera motion, pose, contact, wardrobe/prop state, light direction, landmarks and entry/exit framing; inspect adopted frames with `video-analysis` and never assume `#last` is crisp. Use `performance-direction` for expressions/gaze/dialogue reactions and `motion-design` for weight/contact/object motion when detailed direction is needed; load `cinematography`, `spatial-composition` or `character-blocking` only when designing that dimension. These are conditional loads, not prerequisites for reading this skill.
5. Keep camera position, focal length and cut points in the storyboard and shot nodes, not in the base script. Reference confirmed Library entities via `@{id}` or `@{id/variant}` instead of duplicating appearance paragraphs; use `reference-binding` for selectors or input roles.
6. Materialize each approved shot as one generation node XML under `canvases/<canvas>/nodes/<id>.xml` on its production-unit canvas; keep prompt and `<inputs>` self-contained and never copy node IDs to another canvas (promote results into an entity variant instead). Wait for user confirmation of the shot table before generating keyframe or video batches; generation and extra retries need explicit compute authorization, and check actual frames with `visual-review` before acceptance.

## Default Templates

If the user attached `@template:` blocks, follow them; otherwise load applicable defaults via `read_template`: `doc/script-scene`, `doc/storyboard-table`, `lighting/cinematic-mood`.

## Pitfalls

Drafting from the immediate previous shot alone and missing an earlier nonadjacent state change; generation prompts referencing the script/storyboard instead of carrying needed text; fixing a handover pose by guesswork or assuming `#last` is crisp; copying node IDs across canvases instead of promoting a result; mixing camera, performance and action into one instruction; generating keyframes before the table is confirmed.
