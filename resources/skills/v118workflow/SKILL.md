---
name: v118workflow
description: Combines Openflow v1.1.8 screenwriting methods, 12 narrative techniques, 11 art styles, and asset, storyboard, image, and video prompt knowledge to produce a novel or script stage by stage with confirmation. Maintains one script canvas, one asset canvas, and one production canvas per episode; used to reproduce the legacy workflow, produce episodes, or continue an existing production, and does not start production when discussing or editing the skill itself.
metadata:
  version: "1.1.0"
  displayName: v1.1.8 episode production workflow
  author: Openflow
  github: https://github.com/ZhiliangLiu/Openflow-app
---

# v1.1.8 episode production workflow

Convert the legacy "screenwriting pipeline + production pipeline + video workbench" into current Openflow canvas operations. The execution order for every step is: **read confirmed inputs → complete this stage → save to the designated canvas → read back and check → show results → wait for user confirmation**. A chat summary cannot replace canvas output, and a started task cannot replace successful media.

This skill contains both sub-workflows and the professional knowledge needed to complete them. Read the reference for the current stage first, then read the general methods and the chosen genre/style in `references/knowledge/` as required by that reference; do not declare completion after filling in a few summaries from the process table, and do not apply every genre and art style at once. See [source mapping](references/sourceMap.md) for legacy sources and migration trade-offs; do not call the legacy database, XML writing, or sub-agent-specific interfaces, and do not automatically apply another workflow's model routing.

Check stage acceptance against the [output contract comparison](references/sourceMap.md#stage-output-contract-comparison) for content, count, source mapping, and status. Keep the legacy core outputs and the two production routes here; canvas storage, step-by-step confirmation, and generation acceptance are migration requirements. Do not treat identical stage names or created files as identical output, and do not promise that two AI generations will be word-for-word or frame-for-frame identical.

## Locate progress and canvases first

1. Confirm the current project, the user's goal for this session, existing inputs, and confirmed results. When a complete final script already exists, first store it verbatim in the formal nodes of the main script canvas according to the initialization steps, then proceed to base assets or the target episode production; do not reverse-engineer a fictional novel, event table, or skeleton. For a continuation, resume from the first unconfirmed stage.
2. Read [project initialization and archiving](references/projectSetup.md) and [canvas execution](references/canvasOperations.md) first, and verify tools, file locations, and current nodes. Reuse confirmed configuration and add only the gaps that affect the current step.
3. All canvases live in the **project workspace chosen by the user**, not in the skill installation directory. The default structure is below; an existing project may reuse folders and names the user has confirmed, but still keeps one main script canvas, one main asset canvas, and one production canvas per episode.

```text
项目工作区/
└─ 画布/
   ├─ 剧本.json
   ├─ 资产.json
   └─ 分集/
      ├─ 第001集.json
      ├─ 第002集.json
      └─ …
```

| Canvas | Sole formal content |
| --- | --- |
| Script | Project configuration, source index, chapter events, story skeleton and per-episode outline, adaptation strategy, formal scripts for each episode, canvas path index |
| Assets | Series-wide base and derived assets, parent-child relationships, visual settings, prompts, selected images, episodes used |
| Episode N | Script source/working snapshot for this episode, director plan, storyboard table, reference media nodes, storyboard images, video, selection and delivery records |

Images in an episode canvas are local references to the same asset files, not a second formal asset library. Cross-canvas edges are not allowed; switch to read the real asset output first, then create reference nodes in this episode. Media files keep their host-returned locations; do not move generation results under `assets/` just to tidy the canvas folder.

The current `addCanvas` has no directory parameter. You must complete file-tree placement and rediscover real paths/IDs through the [canvas archiving method](references/canvasOperations.md#canvas-creation-and-archiving) before filling in outputs; do not leave all canvases in the root directory and declare archiving complete.

## Main flow and confirmation gates

Each row is an independent stage; read that row's reference and its specified knowledge before executing. Outputs that already have explicit confirmation may be reused with their source recorded; "skip" requires an applicable reason and an explicit user choice. When the project does not involve adapting a source work, chapter events, the skeleton, or the strategy may be shortened or skipped according to existing inputs, but do not invent experiences.

| Step | Sub-workflow | Where the output lands and what must be confirmed this time |
| --- | --- | --- |
| 0 | [Project initialization](references/projectSetup.md) | Script canvas: project configuration, scope, folders, and canvas index |
| 1 | [Source and chapter events](references/sourceEvents.md) | Script canvas: actual chapters and event table; confirm source coverage and facts |
| 2 | [Story skeleton](references/storySkeleton.md) | Script canvas: story core, character arcs, per-episode outline, cut records; confirm the episode plan |
| 3 | [Adaptation strategy](references/adaptationStrategy.md) | Script canvas: adaptation principles and boundaries; confirm trade-offs |
| 4 | [Episode scripts](references/episodeScript.md) | Script canvas: the complete script for this episode; by default confirm one episode at a time, then decide which episode to write next |
| 5 | [Base asset extraction](references/baseAssets.md) | Asset canvas: characters/scenes/props and the episodes they appear in; confirm reuse, new assets, and visual settings |
| 6 | [Asset image production](references/generateAssets.md) | Asset canvas: base asset prompts and images; confirm the generation plan first, then confirm the adopted images |
| 7 | [Director plan](references/directorPlan.md) | Current episode canvas: scene breakdown, dialogue counts, emotion, transitions, and notes |
| 8 | [Derived asset analysis](references/deriveAssets.md) | Asset canvas: this episode's derived list and parent assets; confirm all, some, adjust, or skip |
| 9 | [Asset image production](references/generateAssets.md) | Asset canvas: selected derived images; if no derived assets are needed, record the skip explicitly |
| 10 | [Storyboard table](references/storyboardTable.md) | Current episode canvas: scene→segment→shot, real asset mapping, and check results |
| 11 | [Storyboard panel placement](references/storyboardPanel.md) | Current episode canvas: create text, reference, image/video nodes according to the actual mode; confirm count, duration, and connections |
| 12 | [Storyboard images](references/storyboardImages.md) | Current episode canvas: storyboard images for the first-frame mode; pure-text multi-reference mode may skip, with the reason recorded |
| 13 | [Video and delivery](references/videoProduction.md) | Current episode canvas: video prompts/configuration → generation results → selection and delivery, three independent confirmation gates |

Steps 7–13 repeat for each episode. After finishing this episode, let the user choose which episode to continue with; do not interpret "one episode finished" as the whole series being finished. Base assets may be completed in batches as the confirmed script requires, and are still maintained in the same asset canvas across episodes.

## How knowledge is used along the flow

| Work | Knowledge that must be read | Output that must be implemented |
| --- | --- | --- |
| Story skeleton, adaptation, episode scripts | [Screenwriting methods](references/knowledge/scriptCraft.md) + this project's genre in [narrative genres](references/knowledge/narrativeGenres.md) | Script canvas: character desire and obstacles, character arcs, emotional progression, information release, reversals/setups, and specific adaptation trade-offs |
| Base/derived asset design and prompts | [Asset design](references/knowledge/assetDesign.md) + the chosen style in [art styles](references/knowledge/visualStyles.md) | Asset canvas: character recognition anchors, scene space and color/light, prop structure, variant differences, executable prompts, and adopted versions |
| Director plan and storyboard | [Shot design](references/knowledge/shotCraft.md) + this project's narrative genre; when visual expression is involved, read the chosen art style | Episode canvas: shot intent, visible information range, blocking and axis, rhythm, and continuity, carried into the director plan and specific shots |
| Storyboard image prompts and acceptance | [Image prompts](references/knowledge/imagePromptCraft.md) + the chosen art style | Episode canvas: first-frame state, shot size/orientation, real reference mapping, model-adapted prompts, and check results |
| Video prompts and acceptance | [Video prompts](references/knowledge/videoPromptCraft.md) + the chosen art style's video expression methods | Episode canvas: timing/action/sound written for the chosen mode, real reference binding, dynamic continuity, and segment-by-segment acceptance |

Narrative genre determines how information, emotion, and shots are organized; art style determines form, material, color/light, and expression. The two are chosen independently; do not treat "suspense" as an art style or "clay" as a plot genre. If the user has already made an explicit choice, use it; if not, propose a reasoned plan based on the content, and write it into the project configuration after confirmation.

Knowledge is not additional plot authority. During the screenwriting stage, structural and reversal methods may be used within the adaptation scope the user permits; once the script is final, genre techniques only guide the presentation of confirmed events, and must not add red herrings, change the ending, swap event order, or add scenes on their own. Style examples also cannot override confirmed character identity, world setting, and reference images.

When general methods, genre exceptions, and legacy model templates conflict, satisfy the user's confirmed content and the current tools' real capabilities first, then adopt the method that matches this project. Legacy single-line fast pacing, fixed shot lengths, skin-tone/height templates, and similar items are not forced onto every project; see each knowledge file for the applicable conditions of commercial short drama, ensemble casts, negative space, and special variants.

Each time, write only the **methods and results actually used by this project** into the corresponding canvas: for example, which clue is hidden in this scene, why a character stays turned sideways, where the key light in a scene comes from, which features of the parent image remain unchanged. Do not copy an entire knowledge document into nodes, and do not record only "referenced a certain skill" without a reviewable production decision.

## How to confirm each step

- First write this stage's complete, reviewable result into the canvas, and read it back through tools to confirm it was saved; long text may be split into nodes by chapter, episode, or scene, but formal content must not be truncated. Use `fitCanvas` to show this result.
- In the current canvas's "Stage record" text node, write the stage/episode number, input version, output node IDs, check results, status, and pending decisions. Status distinguishes `draft`, `pending confirmation`, `confirmed`, `generating`, `failed`, `pending review`, and `skipped`.
- Show the canvas name and relative path, output summary, specific issues, and next-step content. Use the available `askUser` to let the user choose "confirm and move to the next step / modify specified items / redo the current step"; when there is no question tool, ask in the conversation and wait. End this stage before the user replies; do not create next-stage production nodes or trigger media generation early.
- After the user answers, record their decision. Modify only the items the user specified, read back the revised result, and confirm again; do not treat a passed check, a cancelled question, a skipped Q&A, a timeout, or silence as approval. "Continue" advances only the next stage currently awaiting confirmation.
- Configuration, assets, or specific generation batches the user has explicitly confirmed remain valid; do not ask for the same authorization again. If the user explicitly authorizes batching the same stage across multiple episodes, execute within that scope and present the results together; without such authorization, still confirm episode by episode, and do not treat the whole-project goal as approval for the entire flow.
- A generation plan should include the actual model/mode, objects and counts, prompts, references, duration/aspect ratio/resolution, and known costs; mark unknown costs as unknown. Call generation only after the current batch scope is confirmed. After a failure, verify the real status first; extra candidates, model changes, or billable retries must not exceed the confirmed scope.

## Continuations, revisions, and failures

For every continuation, rely on canvas content and the user's confirmation records, not chat memory alone. When existing results lack confirmation, show the existing results and obtain confirmation first; do not regenerate.

After changing upstream content, mark the actually affected downstream work: script changes call for checking this episode's director plan/storyboard/video, and asset version changes call for checking storyboards/videos that reference that asset. Mark them as pending review, keep the original output and selection records, and do not automatically redo the whole series. Confirmations that are unaffected remain valid.

When sources are missing, directories are not placed, tools are missing, or writes fail, state the specific unfinished items and recovery steps. Do not package chat text, empty nodes, fake file paths, old outputs, or started tasks as a completed stage. Handle only the scope the user requested this time; when only consulting or editing the skill, do not create a production project.
