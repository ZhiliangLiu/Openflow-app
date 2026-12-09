# Turning the storyboard table into canvas nodes

The input is the confirmed storyboard table; the output is checkable production units in the current episode canvas. This stage does not start image or video tasks.
For specific node tools and fields, see [canvasOperations.md](canvasOperations.md); do not copy legacy storyboard panel XML.

## Prerequisites

- Read back the confirmed director plan, storyboard table, and confirmation records from the current episode canvas, for example `画布/分集/第001集.json`.
- Verify selected assets and real images from `画布/资产.json`; when formal dialogue needs rechecking, return to `画布/剧本.json`.
- Read the live model and node capabilities to confirm whether the text multi-reference route or the first-frame route is in use; do not force a choice based on a fixed brand.
- Confirmed models, parameters, and scope remain valid; when the route changes, first explain its impact on node count and inputs and obtain confirmation.
- When the storyboard contains "media pending/plan pending confirmation" items, create executable units only for the subset the user has confirmed and whose dependencies are complete, preserving the original shot/segment numbers item by item; keep unresolved items as complete text plus gap records, and do not count them as completed panels. When any necessary shot within a multi-reference segment is blocked, the whole segment is pending; do not delete that shot and generate the remaining shots.

Read knowledge for the chosen route before converting to nodes: Route A reads the mode selection and shared constraints in [video modes and templates](knowledge/videoPromptCraft.md), and verifies that the confirmed segment can be carried by the current mode; Route B reads [storyboard image prompts and first-frame knowledge](knowledge/imagePromptCraft.md) in full, and selects the Chinese prose paragraph or English JSON body template according to the actual image model. Both routes use [shot knowledge](knowledge/shotCraft.md) to check continuity of space and action; for style, take only confirmed entries from [visual styles](knowledge/visualStyles.md). This stage only prepares nodes and notes; do not start tasks just because you read a generation template.

## Route A: text multi-reference

1. Create one video production unit for each confirmed segment, keep segment order and the original duration, and do not merge or split them again; when the model/mode cannot carry the original multi-shot segment, return to storyboard/mode confirmation and do not force a switch to Seedance or delete shots.
2. Keep all shot text, dialogue, sound effects, and timing of the segment in a readable note; do not replace the original storyboard with a summary.
3. Reference the confirmed asset images for this segment and prepare other reference inputs according to model support; not every asset has to be uploaded.
4. Use the confirmed storyboard table's ending/starting states for continuity between segments in the same scene; when the scene changes, do not attach continuous action out of nowhere.
5. Do not force storyboard image generation; prepare them additionally only when the user explicitly chooses to and the model supports the corresponding reference method.

## Route B: first frame

1. Create one independent video production unit for each confirmed shot, with shot order and single-shot duration matching the storyboard table.
2. Prepare a first-frame image node for that shot: keep static moments as originally described, take the real starting instant for continuous action, and do not turn existing states such as standing, staring, or sneering into "about to happen" across the board; the video note keeps the complete action process.
3. For compound shot sizes such as "wide shot → close shot", take the starting shot size for the first frame; do not paint the result state as the first frame.
4. Write the prompt with the complete template for the applicable model in the image knowledge, preserving visual subject, key objects, spatial relations, orientation, emotion, and scene item by item, and bind the actual image inputs of confirmed assets. Nanobanana JSON is the prompt body; do not treat its role/shot/negative fields as node tool parameters.
5. Prepare a last frame only when the current model supports first and last frames and the user has chosen that mode; do not add a last-frame task for every shot by default.

## Reference and prompt rules

- Each reference marker corresponds to one actual media input; numbering of images, video, or audio follows the real input order of the current node; `@图N` is not universal syntax for all models.
- When an image is missing, fix the input or reconfirm the reference scope first; do not delete an image and keep misaligned numbering.
- Blocking and orientation of people in the same scene continue from the confirmed storyboard description; necessary changes must have a narrative or action basis.
- Storyboard image prompts do not carry dialogue and sound effects, but the video note for this unit must preserve them completely.
- Keep the style and lighting already carried by the scene image consistent; do not introduce conflicting settings.
- Keep a clear relationship between input nodes and generation nodes, and avoid mistaking a note card for a configured generation task.

## Verifiable output

The episode canvas shows each unit's shot/segment number, original storyboard text, duration, route, real asset references, and nodes to be generated.
For text multi-reference, the number of video units equals the number of segments confirmed this time with complete dependencies; for the first-frame route, the number of video units equals the number of confirmed shot rows with complete dependencies. Separately list the original planned total and the number pending; only when all are covered do they equal the whole episode's segment count/shot row count.
Units that need images have editable prompts and real reference inputs; units that do not need images clearly mark that choice.
Each unit's episode note also stores: template/mode selection rationale, semantic judgment of the first or last frame, starting shot size and state, spatial baseline/change within the scene, and real reference order and purpose mapping. Keep the complete original storyboard and sound in a readable note; video preparation later writes the complete executable video prompt for that mode.
Arrange the layout in reading and production order; assets remain in the unified asset canvas, and do not create a second formal asset library.

## Read-back and confirmation

Read back the actual nodes and verify item by item whether counts, shot/segment numbers, durations, reference order, and tool fields were saved correctly.
Show the current episode canvas, the route in use, and the estimated generation scope, and wait for the user to confirm production units and prompts.
After confirmation, record the status and stop; if storyboard images are needed, proceed to [storyboardImages.md](storyboardImages.md); otherwise proceed to video preparation.
See [sourceMap.md](sourceMap.md) for residual fields and mode differences of the legacy panel.
