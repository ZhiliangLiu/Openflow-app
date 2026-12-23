---
name: storyboard-shot
description: 'Break scripts into shot tables in docs/ and materialize approved shots as generation nodes on a canvas. Use for "create a storyboard", "break this script into shots", "write a shot list", or "turn approved shots into canvas nodes".'
metadata:
  version: "3.0.0"
  displayName: Storyboard and shot design
  author: Openflow
---

# Storyboard & Shot Design

Use for converting confirmed scripts into structured shot tables as global Library documents under `docs/**/*.md`, and translating approved shots into generation nodes under `canvases/<canvas>/nodes/<id>.xml` on the production unit's canvas. Scripts never reference shots; media prompts never reference documents or sections — write needed script and storyboard content directly into the prompt.

## Rules

1. Read `protocol/doc`, `protocol/gen-node` and `protocol/mentions` before writing files. Run `semantic_query` to verify referenced entity/document IDs; pass `canvas` when checking nodes on a production-unit canvas.
2. Write the shot table as Markdown under `docs/` with front matter required by `protocol/doc`. Required columns per shot: shot ID, duration, join to the previous shot, shot size, camera angle, camera movement, opening state, visible action, ending state, dialogue/audio cue, referenced assets (`@{...}`). Keep dialogue in its original language, because translating alters spoken lines and lip-sync timing.
   - **Join**, settled before the framing. *Continue* (`接着演`): the same camera with no cut; the clip starts from the previous clip's last frame. *Cut* (`切镜头`): everyone stays where they were, and the camera turns at least 30 degrees around them or the shot size changes by a full step (whole body, waist up, face), because every clip is generated anew and from nearly the same camera each small difference shows as a jump. The camera stays on the same side of them, so whoever faced frame left still does. *Skip* (`跳时间`): time or place changes, and the row sets its own opening.
   - **Opening and ending state**, what the camera sees in the first and last second: each person's position, facing, hands, body contact (who is in front or behind, which surfaces touch) and held objects. Unless it is a skip, a row opens in the state the row above ended in, seen from its own camera; the clips know nothing of each other, so these columns are what joins them.
3. Follow `protocol/mentions` scope rules: write the shot's opening state, action, ending state, dialogue and continuity notes directly into `<prompt>`, and never write a shot reference into a document. A prompt-only edit or prompt-help proposal changes only prompt text — it never rewrites the approved storyboard, creates a node, generates or retries.
4. Keep camera position, focal length and cut points in the storyboard and shot nodes, not in the base script. Reference confirmed Library entities instead of duplicating appearance paragraphs; see `protocol/mentions` and `protocol/gen-node` for selectors and input roles.
5. Materialize each approved shot as one generation node XML under `canvases/<canvas>/nodes/<id>.xml` on its production-unit canvas; keep prompt and `<inputs>` self-contained and never copy node IDs to another canvas (promote results into an entity variant instead).
6. Wait for user confirmation of the shot table before generating keyframe or video batches; generation and extra retries need explicit compute authorization, and check actual frames with `visual-review` before acceptance.

## Routing

Route craft and continuity work conditionally; these pointers are not prerequisites for reading this skill.

| Need | Read |
|---|---|
| Story state, nonadjacent reappearances, flashbacks, approved changes, footage versus intent | `continuity` |
| Adjacent cuts, reverse angles, handover matching, screen direction, pose/contact, wardrobe/prop state, light direction, landmarks, entry/exit framing | `continuity` |
| Inspecting adopted frames before acceptance and diagnosing failed dimensions | `visual-review` |
| Camera, lens, framing, geography, lighting, blocking, scale, performance and motion detail | `shot-craft` |
| Dependent-shot wording and model-specific video prompt format | `video-prompting` |
| Multi-segment chaining, opening-role decisions and clean handover frames | `long-video-chaining` |
| Composing multi-reference opening stills or image prompt wording | `image-prompting` |

Inspect adopted frames with `visual-review` before acceptance; never assume `#last` is crisp, because tail frames often suffer motion blur, smear, or turned-away faces.

## Default Templates

If the user attached `@template:` blocks, follow them; otherwise load applicable defaults via `read_template`: `doc/script-scene`, `doc/storyboard-table`, `lighting/cinematic-mood`.

## Pitfalls

Drafting from the immediate previous shot alone and missing an earlier nonadjacent state change; generation prompts referencing the script/storyboard instead of carrying needed text; fixing a handover pose by guesswork or assuming `#last` is crisp; copying node IDs across canvases instead of promoting a result; mixing camera, performance and action into one instruction; generating keyframes before the table is confirmed.
