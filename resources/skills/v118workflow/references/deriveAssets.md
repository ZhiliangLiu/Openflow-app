# Derived asset analysis

Analyze the visual variants required by the currently confirmed script and any designs the user explicitly adds; do not generate images at this stage. See [canvasOperations.md](canvasOperations.md) for canvas operations.

## Inputs and output location

- Read this episode's formal script from `画布/剧本.json`; read base assets, existing variants, and confirmation status from `画布/资产.json`.
- Judge directly from the script and asset descriptions; do not require the director plan to provide a legacy "derived pre-planning list".
- Write the derived list and parent-child relationships uniformly into `画布/资产.json`; the episode canvas keeps only references and notes on applicable shots.
- Parent assets must really exist; when a base asset is missing, record the gap and return to the base asset stage. Do not invent parent nodes or quietly create new base assets.

## Knowledge to load before execution

- Read character styling layers and scene variants in [asset design methods](knowledge/assetDesign.md); when the user explicitly adds needs such as prop states, read the corresponding sections as well.
- Read the current branch in [art style and visual rules](knowledge/visualStyles.md), and read back the asset canvas's "Project visual conventions", parent asset design cards, and confirmed parent images.
- Use the knowledge to refine "invariant items, allowed changes, and linked changes to material/lighting", and write them into the asset canvas; having design knowledge available does not mean expanding the default extraction scope in the table below.

## Default automatic extraction scope

| Type | May extract | Do not extract |
|---|---|---|
| Character | Full outfit changes, transformation effects, body-type or structural form changes | Transient expressions, reddened eyes, local close-ups of hands/eyes/mouth, single-shot poses |
| Scene | Time-of-day variants of the same location: day, night, dawn, dusk | Mere camera-position changes, weather changes, damaged states |
| Prop | This workflow does not derive automatically | All prop state variants |

This is the default extraction boundary of v1.1.8. When the user explicitly requests additional designs such as weather, camera position, or prop states, record the request and use the corresponding knowledge method directly, without being limited by the default exclusions in the table; for existing explicit requirements, do not ask again whether they are needed, and confirm only the undecided design and generation plan.
Default automatic extraction targets asset states that are stable, reusable, and change the overall recognizable appearance; being important to the plot does not mean a new asset must be created. Additional reference images the user has confirmed may keep the same identity and shape while changing only the camera position or a specified state.
When a confirmed image already exists for the same state, reuse it first; when a pending-review version exists, keep revising it and do not create a duplicate variant with the same name.
Each parent asset usually needs only 1–5 justified variants, and zero when none are needed.

## Analysis and writing

1. Check each asset against the script and explicit user requirements one by one, recording the scenes, exact lines, or requirement basis that trigger the change.
2. Distinguish the base state from the target state, and write clearly "differences from the base state" and "identity features that must be preserved".
3. For default automatic extraction, check whether the change can be expressed through a single storyboard shot's action, expression, or composition; if it can, do not create a derived asset. For standalone variant reference images the user has explicitly requested, make a design draft within that scope.
4. Check existing variants and reuse or revise them; add drafts only for states with no corresponding record.
5. Write into the unified asset canvas and record real canvas/node references for parent assets; do not output only a chat list.
6. Implement the design per the corresponding knowledge: for outfit changes, write actual changes to makeup/hair/inner layer/main garment/shoes/accessories rather than a full reset; for time of day, write changes in light sources, shadow length, and which lights are on; for additional prop states, write specific material reactions. Write back the style, color palette, materials, and parent-image locked items together, and do not use them for generation until confirmed.

## Verifiable output

Each item includes: parent asset and parent image reference, derived name, type, invariants, change description, specific visual design, script or user requirement basis, applicable episodes/scenes, and image status.
Names should be short and identifiable, for example "Character name · Combat outfit" or "Courtyard · Night", and must remain traceable to the parent asset.
Descriptions use "differences from the base state · target visual features" and avoid expanding character identity or world settings without evidence.
When the parent image is unconfirmed or unreadable, you may save a design draft, but it must not be marked as ready for generation, and you must not claim a usable reference image exists.
When no variant meets the conditions, write "no new derived assets needed" and the checked scope into the asset canvas and sync this episode's progress.

## Read-back and confirmation

1. Read back the asset canvas and verify the number of new/reused items, parent asset references, script basis, and image status.
   Also verify that the design follows the correct art style conventions: outfit changes do not change the face, time-of-day changes do not change the location; medium expression, materials, and state changes match, and additional variants have separate confirmation evidence.
2. Show three categories of results: newly added, reused, and inputs still missing, and state clearly that images have not yet been generated.
3. Let the user confirm all, some, modify, or skip; variants that are skipped must not continue to be referenced as available images.
4. Write the confirmed scope back into the asset canvas and this episode's progress, and stop this stage.
5. Later, generate the confirmed subset per [generateAssets.md](generateAssets.md); do not start tasks automatically.

## Handoff after partial generation or skipping

Write item by item "required plot state, currently available images, user choice, affected episodes/scenes, subsequent status"; do not leave only the words "skipped".

- When an adopted image with a matching state exists: reuse it directly, record the actual source, and do not generate it again.
- When only the base state exists and the required state does not: keep the plot requirements for outfit changes, night scenes, and so on, along with the not-generated record, and do not pass off the base image as a derived image. The storyboard may still contain a complete text draft, but affected shots are marked "media pending/plan pending confirmation" and must not enter the corresponding media generation or be claimed as production-ready for the whole episode.
- When the user wants to continue with existing images, propose a specific alternative and explain how it preserves the original plot and visual state; update the relevant storyboard and actual references only after that plan is confirmed and the current model can genuinely support it. Do not automatically delete outfit changes/night scenes, and do not interpret "skip generation" as agreement to a visual downgrade.
- Shots unaffected by the gap may continue within the subset the user confirmed; record the whole episode as partially complete and keep the unresolved scope. Without new authorization from the user, do not start the skipped derived-asset tasks again just because downstream work sees the gap.

See [sourceMap.md](sourceMap.md) for how to handle conflicts between sources and legacy decision prompts.
