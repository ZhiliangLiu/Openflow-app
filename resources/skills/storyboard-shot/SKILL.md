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

1. Read `protocol/doc`, `protocol/gen-node` and `protocol/mentions` before writing files. Find entity and document IDs with `semantic_query`; pass `canvas` when checking nodes on a production-unit canvas.
2. **Scene before rows.** Open each scene with a heading and a short header, then its table: **visual strategy** (what picture lets viewers see the change); **space** (landmarks and their relations, the key light's direction from a landmark, the side of the axis the camera keeps); **consistency group** (the entities and exact variants every row shares, such as `@{linxiao/state02-torn-sleeve}`). Rows then differ only in what changes. The app reads rows, not headers, so repeat the needed space and light in each clip's prompt.
   **Rhythm before pictures**: settle dramatic beats, then audio duration, then shot durations, and only then write the pictures and states of the 11 columns (`workflow` reference `references/methods/segmentationAndAssembly.md` section 2).
3. Write the shot table as Markdown under `docs/` with front matter required by `protocol/doc`. The table has these 11 columns, in this order; other files refer to them and do not redefine them:

   `| 镜号 | 片段/生成方式 | 时长 | 接上一镜 | 画面任务 | 镜头 | 开始状态 | 画面与动作 | 结束状态 | 台词/声音 | 关联资产 |`

   Referenced assets are `@{...}`. Keep dialogue in its original language, because translating alters spoken lines and lip-sync timing.
   - **Clip and input mode** (`片段/生成方式`): the video node ID, then the input mode, as in `shot02 / 首帧`. One clip is one generation node and holds one or more rows; rows that share a node ID are the shots of that clip and share its mode. The scene sets clip length: clips of 15–30 seconds are an exception with conditions (`workflow` reference `references/methods/segmentationAndAssembly.md` section 6). Modes: `文生` (no media), `首帧`, `首尾帧`, `参考图`, `参考视频`. The ID is plain text, because a document never references a node.
   - **Viewing task** (`画面任务`): what the audience must understand, at most 15 characters, optionally tagged `开场钩子` or `集尾断点`. It guides the choices in the row and is never copied into a video prompt, because the model draws an intention as text or an object.
   - **Camera** (`镜头`): shot size and angle, then the movement, as `景别/角度 · 运镜`, for example `中景/侧面 · 固定`.
   - **Join**, settled before the framing. *Continue* (`接着演`): the same camera with no cut; the clip starts from the previous clip's last frame, so the row opens a new node. *Cut* (`切镜头`): everyone stays where they were, and the camera turns at least 30 degrees around them or the shot size changes by a full step (whole body, waist up, face), because every clip is generated anew and from nearly the same camera each small difference shows as a jump. A cut may fall inside a clip or between two clips. The camera stays on the same side of them, so whoever faced frame left still does. *Skip* (`跳时间`): time or place changes, and the row sets its own opening.
   - **Opening and ending state**, what the camera sees in the first and last second: each person's position, facing, hands, body contact (who is in front or behind, which surfaces touch) and held objects. Unless it is a skip, a row opens in the state the row above ended in, seen from its own camera; the clips know nothing of each other, so these columns are what joins them.
4. Follow `protocol/mentions` scope rules: write the shot's opening state, action, ending state, dialogue and continuity notes directly into `<prompt>`, and never write a shot reference into a document. A prompt-only edit or prompt-help proposal changes only prompt text — it never rewrites the approved storyboard, creates a node, generates or retries.
5. Keep camera position, focal length and cut points in the storyboard and shot nodes, not in the base script. Reference confirmed Library entities instead of duplicating appearance paragraphs; see `protocol/mentions` and `protocol/gen-node` for selectors and input roles.
6. Materialize each approved clip as one generation node XML under `canvases/<canvas>/nodes/<id>.xml` on its production-unit canvas, with the ID from `片段/生成方式`; all rows with that ID go into its one prompt, and their durations add up to the node duration; keep prompt and `<inputs>` self-contained and never copy node IDs to another canvas (promote results into an entity variant instead).
7. After writing or changing a shot table, run `check_creative_document` on it, with `script` when the document does not reference its script and `clipLimitSeconds` from the chosen model. It checks the 11 columns, durations, clip length, total length against a `目标时长：` line, `@{...}` references, the opening of each *Continue* row, and scripted lines left out or repeated, so do not add up seconds or compare lines by hand. Whether a cut works and a state is complete stays your judgement.
8. Wait for user confirmation of the shot table before generating keyframe or video batches; generation and extra retries need explicit compute authorization, and check results with `visual-review` in three tiers: single shot, seam, full episode.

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
