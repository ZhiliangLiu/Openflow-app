---
name: workflow
description: 'Turn an idea, novel, script, or assignment into a video, from the brief to delivery. Use whenever the user asks to start or continue a video, short drama, comic drama, animation, or film, even from a rough idea: "make a short film", "turn this novel into a series", "turn this novel into a comic drama", "pick up this storyboard", "continue this episode". Pure conversation and skill maintenance do not start production.'
metadata:
  version: "4.5.0"
  displayName: Video production workflow
  author: Openflow
---

# Video production workflow

Guide beginners through one decision at a time in the user's language. Read [response style](references/responseStyle.md) before eliciting decisions or delivering results; use options, examples, and restatement, and restate what can already be inferred (duration, orientation, whether footage exists).

Production is organized by scope: one canvas per production unit (episode, sequence, or standalone video); characters, locations, props, styles, and voices live in the global Library (`entities/**/*.xml`); scripts, storyboards, lore, and notes live in `docs/**/*.md`. Canvas nodes reference Library entities, which appear in the derived reference rail automatically; never place asset copies or style cards on a canvas. Image, video, and audio generation prompts never reference documents or sections—write the needed script content directly into the prompt; only text generation nodes may reference documents. To share a result across canvases, promote it into an entity variant and reference the entity instead of copying nodes. See [canvas and delivery](references/methods/canvasAndDelivery.md) section 1.

## Entry and sequence

Read [SOP routing](references/sopRouting.md) first to distinguish production from emotional messages, non-production requests, impossible requests, and ones missing source materials; resolve those cases before entering production. For a novel, the initial reading and one grouped framing card come between steps 1 and 2, because the format and look chosen there decide the category and which style fits; follow [novel adaptation](references/methods/novelAdaptation.md) section 1. In each round give a result or a concrete next step and close without promising notifications or estimating delivery times.

1. **Confirm preferences.** Read [preferences](references/preferences.md) before opening `openflow.toml` and the project `AGENTS.md`, and reading the current canvas with `getCanvas` once. Follow skill `protocol/manifest` for the `openflow.toml` fields: confirm model defaults, aspect ratio, resolution, fps, and language there; confirm production-unit/canvas organization and other workflow preferences in `AGENTS.md`, recording each decision as made.
2. **Confirm art style.** If the project already has a valid style entity (its ID recorded in `AGENTS.md`, or a `kind="style"` entity the user confirms), reuse it and go to step 3 without a new confirmation image. Otherwise read [global style](references/globalStyle.md) before writing style text in the user's language, showing a confirmation image, or handling footage-only work. Obtain approval before spending compute on the one confirmation image or a rerun. Save and verify the approved text as a Library style entity (`entities/<style-id>.xml`) in the same round. If style is pending, tell the user the style step is missing and hold the script, storyboard, and expanded plan.
3. **Execute the SOP.** Classify the input as task, idea, novel, or script using [SOP routing](references/sopRouting.md) after art style is confirmed (a novel was classified on its framing card), and tell the user which category applies and why. Read that SOP in full; complete its "Must ask before starting" section before offering story options or drafting. Restate known specifications. For duration, episode count, or voiceover, propose conservative values once for confirmation; ask direction questions one at a time and obtain approval before setting duration or episode count. For a novel, ask only what the framing card left open, and lock the multi-episode outline only after every chapter is read.

## Read just before the work

| When | Read |
|---|---|
| Executing a stage in the selected SOP | Only the methods the selected SOP links for that stage; each method stands on its own |
| Writing a script | [Script format](references/methods/formatRules/script.md), even if the SOP does not list it |
| Writing any generation prompt | [Prompt writing](references/methods/promptWriting.md), then the matching format rules for [asset images](references/methods/formatRules/assets.md), [Seedance](references/methods/formatRules/seedance.md), [MiniMax H3](references/methods/formatRules/minimaxH3.md), [Gemini Omni](references/methods/formatRules/geminiOmni.md), or, for any other video model, the [generic format](references/methods/formatRules/generic.md). Preserve required model syntax. |
| Finalizing a script, asset table, storyboard, or prompt | [Saving finalized work](references/methods/canvasAndDelivery.md) section 6 |
| Preparing to generate, choosing what to try first, checking status, or accepting output | [Canvas and delivery](references/methods/canvasAndDelivery.md) for authorization, the first test, status checks, and delivery evidence. Start generation only after explicit authorization because it consumes compute. |

When the user says "what's next" or "continue", write the next document directly, without asking them to reorder stages or choose how to batch drafting. A full-episode storyboard goes in its own round before the first video prompt, even when the user asks to see clip 1 first.

## Basis and precedence

Follow the user's current instruction, then host instructions and other applicable installed skills, then this workflow's SOP and methods, then general practice. The selected SOP supplies the category's values when its method differs; SOP numbers are starting values. Use the current model interface or documentation when it gives different time-sensitive limits. Take orientation, aspect ratio, resolution, fps, and language from `openflow.toml` creative defaults; take workflow preferences from the project `AGENTS.md`.

Search online only when the user explicitly asks, for example "search it for me". If there is no result, say once that nothing was found and proceed with the starting value; avoid repeated searches, including verifying model limits supplied by the SOP. When work costs money or someone else must accept it and the client's standard is unclear, offer two concrete options and ask before proceeding.

## Stages shared by the SOPs

S0 project specifications (duration, episode or clip count, audience, versions); S1 material selection, episode outline, script or screenplay; S2 inventory of character, scene, and prop assets to reuse, add, or source from real footage; S3 asset image boards, revisions, tests, and adoptions; S4 storyboard, clip count, and prompts in the chosen model's format; S5 generation and assembly with continuity across clips; S6 voiceover, sound effects, score, and subtitles; S7 acceptance against the SOP checklist and delivery of each version.

## Skills by stage

The creative skills below are standalone and directly readable. Call `read_skill` with the exact skill ID; batch up to eight names in one call (for example `read_skill({"names":["shot-craft","visual-review"]})`), and use `reference` only for a single skill's relative file. Load only the rows needed for the current stage or task; these are direct stage loads, not recursive prerequisites, and no skill requires reading another skill before use.

| Stage | Direct `read_skill` names | Use for |
|---|---|---|
| S1 | `continuity` | Prior events, last relevant nonadjacent appearances, persistent/temporary states, flashbacks, approved changes, actual-versus-intent conflicts |
| S2 | `asset-design` | Inventory, design, and maintain Library entities (characters, locations, props, styles, voices) and reference-sheet nodes |
| S2–S3 | `image-prompting` | Writing or minimally editing image prompts in the project language; first-frame and multi-reference composition wording |
| S2–S5 | `shot-craft` | Camera, framing, composition, staging, blocking, movement, performance, action and physics, lighting, and color |
| S3–S5 | `video-prompting` | Model-specific video prompt formats from story and footage |
| S3–S5 | `visual-review` | Inspecting actual reference images and generated frames against intended facts, diagnosing the failing dimension, acceptance evidence |
| S4 | `storyboard-shot` | Breaking scripts into shot tables in `docs/` and materializing approved shots as generation nodes |
| S4–S5 | `continuity` | Recovering prior states while drafting dependent shots; matching adjacent shots, pose, handover contact, camera motion, next opening state |
| S4–S5 | `long-video-chaining` | Multi-segment long takes exceeding a model's single-generation cap, per-clip first-frame versus reference decisions, clean handover frames, re-anchor bridges, sequence wiring |
| S7 | `continuity`, `visual-review` | Final story and shot continuity against adopted footage; acceptance evidence per deliverable |

Skills not listed in the stage table still apply when their scope matches: `project-migration` during a legacy project migration, `template-authoring` when turning a repeated pattern into a project template, and the protocol skills when editing protocol files.

## Single-owner workflow methods

Workflow-owned methods are not standalone skills and keep one owner under this skill. Refer to each by its **method name plus workflow-root reference**, and load it with `read_skill` for the `workflow` skill and one relative `reference`, for example `read_skill({"names":["workflow"],"reference":"references/methods/formatRules/seedance.md"})`; never traverse files from another skill. The existing links in this file point to these same references.

- `storyDevelopment` (`references/methods/storyDevelopment.md`), `novelAdaptation` (`references/methods/novelAdaptation.md`), `scriptsAndNarration` (`references/methods/scriptsAndNarration.md`), `assetDesign` (`references/methods/assetDesign.md`), `lightingAndColor` (`references/methods/lightingAndColor.md`), `shotDesign` (`references/methods/shotDesign.md`), `segmentationAndAssembly` (`references/methods/segmentationAndAssembly.md`), `actingAndMovement` (`references/methods/actingAndMovement.md`), `sound` (`references/methods/sound.md`), `promptWriting` (`references/methods/promptWriting.md`), `generationAndRevision` (`references/methods/generationAndRevision.md`), `canvasAndDelivery` (`references/methods/canvasAndDelivery.md`).
- Project and routing references: `globalStyle` (`references/globalStyle.md`), `preferences` (`references/preferences.md`), `responseStyle` (`references/responseStyle.md`), `sopRouting` (`references/sopRouting.md`), and the SOP files under `references/sop/`.
- Model-specific format files stay under `references/methods/formatRules/`: `script` (`references/methods/formatRules/script.md`), `assets` (`references/methods/formatRules/assets.md`), `seedance` (`references/methods/formatRules/seedance.md`), `minimaxH3` (`references/methods/formatRules/minimaxH3.md`), `geminiOmni` (`references/methods/formatRules/geminiOmni.md`), `generic` (`references/methods/formatRules/generic.md`, the fallback for video models without their own file).

The standalone skills and workflow methods never replace the user's language, content confirmation, generation authorization, or result adoption. Any generation batch or retry still requires the explicit authorization and six-item plan in `canvasAndDelivery` (`references/methods/canvasAndDelivery.md`), including a plain-language statement that it will use compute.

## Default Templates

When drafting entities, scripts, storyboards, or reference sheet prompts, follow any `<template>` block attached by the user via `@template:`. If no template is attached, load the stage-appropriate default template(s) via `read_template` (`doc/script-scene`, `doc/storyboard-table`, `doc/idea-bank`, `character/profile`, `character/variant-state`, `location/scene-design`, `prop/design`, `style/art-direction`, `voice/profile`, `sheet/character-turnaround`, `sheet/prop-2x2`, `portrait/front-closeup`, `framing/location-establishing`, `lighting/studio-neutral`, `lighting/cinematic-mood`).
