# Asset prompts and image generation

Base assets and derivative assets are both completed in `画布/资产.json`. For specific nodes, connections, generation and status operations, see [canvasOperations.md](canvasOperations.md).

## Input and preparation

- Use the confirmed asset list, descriptions, style and generation scope for this pass to check the actual asset nodes and existing images.
- Before executing, read the corresponding category, variants, prompt templates and acceptance sections in [Asset design method](knowledge/assetDesign.md), then read the common rules and the selected branch of [Visual style and visual rules](knowledge/visualStyles.md); read the confirmed "project visual conventions" back from the asset canvas and turn them into the concrete design for this pass — do not just add a style tag.
- Character identity, age, regular clothing and world setting come from the confirmed script and asset design; do not apply the fixed aesthetic of some old style.
- Read the current image model's capabilities, available aspect ratios, resolutions and reference image limits; when the parameters have been confirmed within this scope, keep the authorization.
- Show and confirm unconfirmed parameters or scope changes first; a confirmation of the prompt cannot be interpreted as authorization to generate unlimited quantities.
- For a derivative asset, you must read its confirmed parent image and use the parent image as an actual image input; writing only the parent image path as text does not count as binding a reference.

## Design method

| Asset | Image content | Verifiable requirements |
|---|---|---|
| Base character | Facial close-up, plus three complete full-body views: front, side, back | Follow the four-angle method of most old styles; Guofeng Cyber fills in the material on the old facial seed. Identity, hairstyle, build and clothing consistent; full body not cropped at head or feet, face clear |
| Base scene | Usually a single main view; Guofeng Cyber uses a 2×2 four-direction design sheet with front/right/back/left around the same center point | Spatial subject clear, with readable depth; no characters, silhouettes or human body outlines. Guofeng Cyber four-direction structure, viewpoint height and world light source consistent; other styles do not combine multiple views |
| Base prop | Per style, choose an independent single still life or front/side/back plus details; real-person urban film defaults to a single physical-object photograph | Material, size relationships and function discernible; no holding or wearing human body or hands; photographic still life has a real supporting surface and shadow |
| Character derivative | Use the parent image to keep identity, change only the confirmed outfit change, transformation or form | Old and new characters discernible as the same identity, scope of change consistent with the list |
| Scene derivative | Use the parent image to keep spatial structure and display layout, change the confirmed time period; Guofeng Cyber follows the four-direction design sheet | Location, main layout and core furnishings continuous, time-of-day change clear; four-direction variants change the time of day together, do not change only one cell |
| Explicitly added variants | Design weather/camera position/scene state, prop state, etc. only when the user has separately confirmed them | Use the corresponding knowledge method, lock the unchanged parts; do not expand the default generation scope just because the knowledge base has a template |

Character multi-view sheets and Guofeng Cyber scene four-direction sheets are asset identification material, not the aspect ratio of the final film; choose an appropriate asset image aspect ratio according to current model capabilities. For the four-direction method and how to handle it when the model cannot accommodate it clearly, see [Scene four-direction design](knowledge/assetDesign.md#chinese-style-cyber-scene-four-direction-setup).
Write the subject, structure/material, necessary style and prohibited items separately in the prompt, to avoid long style phrases obscuring the asset itself.
Make characters, scenes and props concrete according to the design cards and templates in the knowledge; preserve branch differences such as the natural skin feel/suitable fine grain of real-person film, clay handcraft traces or flat solid color blocks. Use separate negative words only when the current model supports them, and check for positive/negative conflicts.
Lighting and color tone are confirmed uniformly in the scene assets and carried through to later storyboards; do not redefine a set of visual foundations for every shot.

## Prompt confirmation and generation

1. Write each core identification, design decisions such as color palette/light source/material/display method, the final prompt, reference image sources and the parameters of this pass into the asset canvas, and link them to the visual convention version; reuse already confirmed content first.
2. Read back and show the prompts and generation scope; if confirmation is missing, stop here; if explicit authorization already exists, do not ask for the same permission again.
3. Create or update image generation nodes and actual reference inputs according to real-time node tool information; do not invent plugin fields.
4. Start only the pending generation items within the confirmed scope; keep existing selected images and candidates, and do not rerun everything by default.
5. Record the actual task/node identifiers and the 「生成中」 (generating) status; sending a request does not mean the image has succeeded.
6. Follow the [status check timing](../../workflow/references/methods/canvasAndDelivery.md#7-checking-generation-status). Read back the results when available. For failures, report the item and reason, then revise the scope before deciding whether to retry.
7. After switching canvases, resume status verification using the recorded original node and task. A switch alone is no basis to relaunch.

## Image acceptance and confirmation

- Actually view successful images and check the requirements in the table, style consistency, reference identity and clear defects; do not judge quality based only on the prompt.
- Check views, materials, light sources and state changes according to the acceptance items for the category in the knowledge file; "clear" must not be mistaken for eliminating all real pores, clothing wrinkles, handcrafted texture or intentional photographic grain.
- Read back to confirm the images are saved and accessible, and that the generation results correspond to the asset entries and parent-child relationships.
- Show each candidate and any problems found, and let the user choose to adopt, redo a part, or keep it for now; an unselected version is still a candidate.
- After the user confirms, record the real reference of the selected image, the applicable scope and the confirmation status; this episode's canvas references only these assets.
- This stage ends at asset acceptance and does not automatically generate storyboards or videos; the main flow advances step by step afterward.

## Completion criteria

Every item within the confirmed scope has a real, readable image and a clear status, or failed/skipped items are explicitly listed.
Derivative assets can be traced back to the parent asset and the actual parent image input, and reused assets have not been unintentionally overwritten.
For the complete method sources, see the asset design and generation mapping in [sourceMap.md](sourceMap.md).
