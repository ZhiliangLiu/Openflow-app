# Storyboard image generation and acceptance

This stage handles only production units that have been confirmed to need storyboard images. For generation, status queries, and read-back methods, see [canvasOperations.md](canvasOperations.md).

Before starting, read [Storyboard image prompt and first-frame knowledge](knowledge/imagePromptCraft.md), and review the model template, single-frame semantics, and item-by-item quality requirements adopted by the production unit; for style, check only the confirmed entries in [Visual style](knowledge/visualStyles.md). Reuse approved prompts; when a substantive omission or contradiction is found, revise and confirm first, and do not use template conversion as an excuse to change approved content without authorization.

## Inputs and destination

- Read the confirmed storyboard table, production units, image prompts, and generation scope from the current episode canvas, for example `画布/分集/第001集.json`.
- Reference images come from confirmed asset versions in `画布/资产.json`; check that parent-child status matches this shot's story.
- Generation nodes, candidate images, adopted images, and acceptance records all stay in the current episode canvas, retaining shot and segment numbers.
- When multi-parameter text has not selected storyboard images, record in this episode that "this route does not need storyboard images" and continue the main process without creating empty image tasks.

## Pre-generation checks

1. Read back the real nodes and current tool capabilities, and verify the prompt, adopted template, model, ratio, resolution, input count, and current scope; structured JSON belongs only to prompt text and does not become an extra node configuration field.
2. Confirm item by item that reference images are actually readable, and that image order matches the reference markers in the prompt.
3. Per image knowledge, trace each item back to the original storyboard and check that the first frame preserves the static state; for continuous action, take the real starting instant, including the confirmed scene, all key subjects and objects, composition, orientation, and emotion; do not turn a static expression into a preparatory action, and do not use the result state to the right of a shot-size arrow as the first frame.
4. The last frame is used only for a confirmed first-and-last-frame mode supported by the model; check that it matches the same shot's first frame and the complete action.
5. Confirmed parameters and scope are reused; any expansion of scope, change of reference images, or redo request must be made explicitly known to the user.

Write the source version, starting-state judgment, reference mapping, and unresolved items of this "image conversion check" into the existing unit description of this episode. Do not check only in chat, and do not create a separate canvas for each kind of knowledge.

## Execution

1. Use actual node tools to start the authorized scope and record the real node and task return information.
2. When the task has only started, mark "generating"; do not report "storyboard image completed".
3. Follow the [status check timing](../../workflow/references/methods/canvasAndDelivery.md#7-checking-generation-status) and record succeeded and failed items separately.
4. After switching canvases, use the recorded original node and task when a status check is due. Verify the result before any retry.
5. After success, read back the node and output image, and confirm the image is saved and can be opened; on failure, retry only the explicitly selected items.

## Image acceptance

Look at the actual images and check item by item against the corresponding storyboard:

- Character identity, scene, and props match confirmed assets; no wrong person, missing person, or extra subject.
- The base or derivative state is chosen correctly, and clothing and time of day do not jump within the same scene without reason.
- Shot size, viewpoint, position, orientation, and subject action state correspond to the original shot, and the first frame does not complete the whole action in advance.
- Hands, occlusion, character interaction, and prop ownership are understandable, and key story information is not cropped or drawn incorrectly.
- Spatial relationships and emotion connect between adjacent shots in the same scene, and style and lighting do not clearly conflict with reference images.
- The subject and key story details are clear; depth of field, fog, or a confirmed grain texture must not conceal necessary information, and do not delete a user-confirmed style because of legacy template banned words.
- No accidental subtitles, watermarks, or interface text; in-scene text required by the script is checked against the corresponding design.

For reflections, check identity, action, and visible body parts against the actual mirror or water surface and camera position; do not mechanically flip left and right. When there is currently no ability to view images, record it for the user to preview, and do not claim to have seen the image based on a path or generation status.

## Read-back and user confirmation

1. Bind actual candidates and issue records to the corresponding production unit; do not just list failures in chat.
2. Show images, corresponding shot numbers, and brief inspection conclusions, and let the user confirm adoption, prompt revision, redo, or skip.
3. Successful images without adoption confirmation remain candidates and cannot automatically become accepted video inputs.
4. After the user decides, write the real references of adopted images and read back to confirm they were saved.
5. Skipping a shot that needs a first frame makes the corresponding video input incomplete; record it as pending and do not quietly switch to another route.
6. Save the completed, failed, and skipped list in this episode's canvas, stop this stage, and do not automatically start video tasks.

For subsequent video preparation, see [videoProduction.md](videoProduction.md); for legacy sources, see [sourceMap.md](sourceMap.md).
