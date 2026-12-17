---
name: workflow
description: 'Turn an idea, novel, script, or assignment into a video, from the brief to delivery. Use this workflow whenever the user asks to start or continue a video, short drama, comic drama, animation, or film, even if all they have is a rough idea: "make a short film", "turn this novel into a series", "pick up this storyboard", "make me a short film", "turn this novel into a comic drama", "continue this episode". Read the skill before planning the next production step. Pure conversation and skill maintenance do not start production.'
metadata:
  version: "4.4.0"
  displayName: Video production workflow
  author: Openflow
  github: https://github.com/ZhiliangLiu/Openflow-app
---

# Video production workflow

Guide beginners through one decision at a time in the user's language. Read [response style](references/responseStyle.md) before eliciting decisions or delivering results. Use options, examples, and restatement to help the user decide. Restate what can already be inferred, such as duration, orientation, and whether footage exists.

Production is organized by scope: one canvas per production unit (an episode, sequence, or standalone video); characters, locations, props, styles, and voices live in the global Library (`entities/**/*.xml`), and scripts, storyboards, lore, and notes live in `docs/**/*.md`. Canvas nodes reference Library entities, which appear in the derived reference rail automatically; never place asset copies or style cards on a canvas. Image, video, and audio generation prompts never reference documents or document sections—write the needed script content directly into the prompt; only text generation nodes may reference documents. To share a result across canvases, promote it into an entity variant and reference the entity instead of copying nodes. See [canvas and delivery](references/methods/canvasAndDelivery.md#1-how-to-read-the-canvas-and-where-things-live).

## Entry and sequence

Read [SOP routing](references/sopRouting.md) first to distinguish production from emotional messages, non-production requests, impossible requests, and ones missing source materials. Resolve those cases before entering production. In each round, give a result or a concrete next step. Close the round without promising notifications or estimating delivery times.

1. **Confirm preferences.** Read [preferences](references/preferences.md) before opening or creating the project `AGENTS.md` and reading the current canvas with `getCanvas` once. Confirm the model, frame, and production-unit/canvas organization in order. Record each decision as it is made.
2. **Confirm art style.** Read [global style](references/globalStyle.md) before writing the style text in the user's language, showing a confirmation image, or handling footage-only work. Obtain approval before spending compute on the one confirmation image or a rerun. Save and verify the approved text as a style entity in the Library (`entities/<style-id>.xml`) in the same round. If style is still pending, tell the user that the style step is missing and hold the script, storyboard, and expanded plan.
3. **Execute the SOP.** Classify the input as task, idea, novel, or script using [SOP routing](references/sopRouting.md). Choose the category only after the art style is confirmed, then tell the user which one applies and why. Read that SOP in full. Complete its section 2 ("Must-ask before starting") before offering story options or drafting. Restate known specifications. For duration, episode count, or voiceover, propose conservative values once for confirmation. Ask direction questions one at a time and obtain approval before setting duration or episode count.

## Read just before the work

| When | Read |
|---|---|
| Executing a stage in the selected SOP | Only the methods and sections listed for that stage in section 6. Each method stands on its own. |
| Writing a script | [Script format](references/methods/formatRules/script.md), even if the SOP does not list it |
| Writing any generation prompt | [Prompt writing](references/methods/promptWriting.md), then the matching format rules for [asset images](references/methods/formatRules/assets.md), [Seedance](references/methods/formatRules/seedance.md), or [MiniMax H3](references/methods/formatRules/minimaxH3.md). Preserve required model syntax. |
| Finalizing a script, asset table, storyboard, or prompt | [Saving finalized work](references/methods/canvasAndDelivery.md#6-saving-finalized-work) |
| Preparing to generate, checking status, or accepting output | [Canvas and delivery](references/methods/canvasAndDelivery.md) for authorization, status checks, and delivery evidence. Start generation only after explicit authorization because it consumes compute. |

When the user says "what's next" or "continue", write the next document directly, without asking them to reorder stages or choose how to batch drafting. A full-episode storyboard goes in its own round before the first video prompt, even when the user asks to see clip 1 first.

## Basis and precedence

Follow the user's current instruction, then host instructions and other applicable installed skills, then this workflow's SOP and methods, then general practice. The selected SOP supplies the category's values when its method differs. Use SOP numbers as starting values. Use the current model interface or documentation when it gives different time-sensitive limits. Take orientation, ratio, and resolution from project preferences.

Search online only when the user explicitly asks, for example "search it for me". If there is no result, say once that nothing was found and proceed with the starting value. Avoid repeated searches, including to verify model limits supplied by the SOP.

When work costs money or someone else must accept it and the client's standard is unclear, offer two concrete options and ask before proceeding.

## Stages shared by the SOPs

| Stage | Output |
|---|---|
| S0 | Project specifications: duration, episode or clip count, audience, versions |
| S1 | Material selection, episode outline, script or screenplay |
| S2 | Inventory of character, scene, and prop assets to reuse, add, or source from real footage |
| S3 | Asset image boards, revisions, tests, and adoptions |
| S4 | Storyboard, clip count, and prompts in the chosen model's format |
| S5 | Generation and assembly with continuity across clips |
| S6 | Voiceover, sound effects, score, and subtitles |
| S7 | Acceptance against the SOP checklist and delivery of each version |

## Default Templates

When drafting entities, scripts, storyboards, or reference sheet prompts, follow any `<template>` block attached by the user via `@template:`. If no template is attached, load the stage-appropriate default template(s) via `read_template` (`doc/script-scene`, `doc/storyboard-table`, `character/profile`, `character/variant-state`, `location/scene-design`, `prop/design`, `style/art-direction`, `voice/profile`, `sheet/character-turnaround`, `sheet/prop-2x2`, `portrait/front-closeup`, `framing/location-establishing`, `lighting/studio-neutral`, `lighting/cinematic-mood`).
