# Canvas translation for video production

Turn confirmed creative content into semantic project files and a canvas the user can edit and run. This applies to the canvas production stage of the script, novel, and creative skills; creative judgment belongs to the corresponding skill, and this file only explains how to implement it. Tool-call conventions are in the [canvas tool reference](operations.md); no external references are needed.

## 0. Stage-by-stage collaboration

For a confirmed Seedance 2.0/2.5 multi-reference route: first complete and confirm the full script for this scope, then generate character, scene, and prop assets from the script; split the full script into multiple segments, turn all shots of each segment into one video prompt, and feed the assets directly as video inputs. A segment can contain multiple shots and actions and corresponds to one generation node; do not generate keyframes by default. Add the corresponding stage only when the user explicitly asks for special requirements such as a first frame, first and last frames, or a locked composition.

Before splitting segments or drafting prompts, locate the applicable production skill through the live skill catalog. For the bundled workflow, read [asset image format](../../workflow/references/methods/formatRules/assets.md) before writing asset prompts, [segmentation and assembly](../../workflow/references/methods/segmentationAndAssembly.md) before splitting the script, and its [prompt routing](../../workflow/SKILL.md#read-just-before-the-work) before drafting a model prompt. When working in a v1.1.8 project, use its confirmed first-frame or multi-reference route and its own templates.

| Stage | Deliverable shown to the user | Work that proceeds only after confirmation |
| --- | --- | --- |
| Requirements and brief | Known requirements, and the audience/duration/aspect ratio/style/sound/reference purpose still missing | Story and script; ask only a few questions that are necessary at each round |
| Full script | Scene-by-scene text, complete action, and dialogue/OS/VO for this scope, with a beginning, middle, and end; a synopsis cannot replace the text | Extract characters, scenes, and props from the script; do not skip the script just because the subject is familiar |
| Asset design and preparation | Script asset list, prompts by type, character facial close-ups and front/side/back three-view turnarounds, and other actual asset outputs | Generate and accept media within the confirmed scope, reusing qualified existing assets; after approval, make them available to video |
| Script segmentation and video prompts | Script range, internal shots, estimated duration, continuity state, and one complete multi-reference prompt for each segment | A complete segment sample for one clearly defined scope; do not create a separate generation node for each internal shot |
| Video sample | Actual video, inspected content, and points that need adjustment | After the user confirms the result, extend to the shot range they approve |
| Batch production and delivery | Media for the corresponding segments, actual specifications, remaining issues | Editing/compositing or the next batch; without compositing capability, deliver segments and do not claim a finished film |

- At each stage, first complete a reviewable output, then ask "continue with the current plan / adjust" with the available question tool; if that tool is not available, ask in text and wait for a reply. Wait for a real answer before proceeding; do not complete multiple unconfirmed stages in one round, and do not turn every tool call into a question. When a step consumes compute for generation, state the generation plan and the billable nature explicitly.
- When the user has explicitly confirmed or authorized specific consecutive stages, continue them directly. Confirming the brief does not mean confirming the script; confirming asset generation does not mean accepting the generated results; allowing one sample does not mean allowing batch production of the whole film.
- After the user changes content, first update the affected brief, script, generation node and canvas, then show the updated stage output. Do not leave old narration or prompts in files and change only the chat.
- Generation runs from the app's run bar after the project files are complete. The assistant writes files and layout; it does not submit billable generation on its own. State the intended model, ratio, duration and references, and let the user run the node.

## 1. Read the current state, then decide which sources are needed

Use `semantic_query` to find existing entities, documents, generation nodes and canvases; use `getCanvas` for the current canvas layout. Read a source file with `read` before changing it, and keep its revision. Complete whole-project tasks in batches, keeping only the current batch and a summary.

- Entity files live under `entities/`, generation nodes under `nodes/`, semantic docs under `docs/`, canvases under `canvases/`. Query the category instead of guessing a path.
- Locate content by script scene number, segment number, or an existing user name; keep internal shot numbers in the segment prompt. Distinguish same-named objects by id, file and description.
- Text, images and video are content responsibilities; you do not have to create an object for every step. Reuse existing media instead of copying it.
- First complete one production unit of the currently confirmed stage, fill in content, verify references, and then expand to the approved scope. Before assets are confirmed, do not batch-create generation nodes for the whole film.

## 2. Content goes where it can be edited

| Content | Where it goes | How to use it |
| --- | --- | --- |
| Creative brief, full script, segment and shot table | Markdown document under `docs/` | Editable body text and planning; reference it from a generation node only when the whole text is genuinely needed. |
| Character, scene, and prop design | Entity XML under `entities/` | Store name, description and variant media; the asset image belongs to the entity variant, not to the canvas node. |
| Confirmed character, scene, and prop images | Variant media in the entity, or `media/imports/` | Reference the entity or media path from the generation node. |
| All shots of one multi-reference segment | One generation node under `nodes/` | Put real references, sequential shots and style constraints into the node prompt in the route's format. |
| Keyframes or first/last frames for special requirements | The corresponding generation node or entity media | Prepare only when that route has been explicitly confirmed, not as a fixed intermediate step. |
| Canvas layout | A `ref`, `media`, `note`, `group` or `trumanmap` node under `canvases/` | Mount the object or media and place it; the canvas never stores content or edges. |

The operating order is: create or reuse the entity/document/generation node file, query its address with `semantic_query`, mount it with `addCanvasNode`, then arrange with `moveCanvasNodes`. Creating only empty canvas nodes or leaving prompts in chat does not count as completing the stage.

A generation node is XML. Read an existing node of the same kind before writing a new one, keep the root id and kind, and write creative overrides as lowercase hyphenated keys such as `aspect-ratio`, `resolution`, `fps` and `language`. Reference project objects with the DSL (`@{root}`, `@{root/member}`, `@{media:path}`) and built-in selectors such as `#image`, `#first` and `#last`. Do not invent selectors.

Media import must use an existing, readable file. Image names, descriptions and prompts to be generated are not image files. When existing media is on the canvas, reuse it directly; if import capability is missing, state that gap explicitly and do not pass off text paths as media outputs.

## 3. Express input dependencies in the node, not on the canvas

A generation node's structural inputs are declared in its XML `<inputs>` and in its prompt references. The canvas draws the line from those dependencies; there is no connection command and no edge storage.

- Connected document text is context; scripts and segment tables must not be attached as decoration. Read the full script, then convert the original text of this segment and all internal shots into the target prompt; the script remains the content source.
- Image generation prepares assets; video uses confirmed assets and describes the whole segment with a multi-reference prompt. Do not use one style image in place of the tadpole, frog, or pond assets, and do not turn a character three-view turnaround into three characters standing side by side in the video.
- Style images constrain color palette, brushwork or material; character images constrain identity and appearance, scene images constrain the environment and space, and prop images constrain object form. Add video or audio references only when the current task needs them and the target supports them.
- For every piece of media actually used, write the reference marker, the media name and the specific purpose in the prompt. When there are multiple characters, state separately who does what.
- An ordinary reference image is not automatically a first or last frame. First/last-frame constraints require a node or selector that supports that method and the correct order; do not claim the setting is complete just by writing "as the first frame" in the prompt.
- Re-read the node with `read` and check `semantic_query` diagnostics after editing inputs. If numbering cannot be confirmed, do not guess and do not ask the user to run generation.

## 4. Verify current capabilities before the user runs generation

Read the generation node's prompt, parameters and media references; show what will be generated this time and how many items, the model, aspect ratio/resolution/video duration, the full prompt and references, and state that charges will be incurred. The user starts the run from the run bar only after explicit consent. If the cost has no reliable quote, say it is unknown. The same applies to a single image, variants and samples; one specific batch may be confirmed once, while additions beyond the approved scope, regeneration or billable retries require new confirmation.

Model, ratio, resolution, mode, duration and sound options must match what the user has currently confirmed. Parameters are declared by the model schema; when the schema is unavailable, say so and do not guess. Writing "9:16" in the prompt does not turn a `16:9` node into portrait, and writing "6 seconds" does not override an actual `4` seconds.

Proceed along the confirmed dependencies: full script → character/scene/prop assets → script segmentation and per-segment multi-reference prompts → segment samples → the remaining approved segments. The planning table records duration; formal Seedance prompts are organized by shot number by default rather than with absolute-second timelines. Reuse existing assets directly, do not add keyframes for every shot, and do not ask for repeated generation of the same node.

When a request fails, first read the run diagnostics and check the node parameters and references. Within confirmed specifications, you may correct clear parameter-format problems; do not lower resolution, shorten duration, switch model/mode, remove references or change sound on your own just to "make it run". Explain the impact of such changes and ask the user first.

## 5. Treat submission and completion separately

After the user starts a run, the task is only submitted; do not immediately claim there is new media, and do not trigger the same run again. Check status through the app's task state, not by re-reading an old output file as proof.

- Follow the production workflow's [status check timing](../../workflow/references/methods/canvasAndDelivery.md#7-checking-generation-status). Use only the notification, wait and status capabilities the host actually provides.
- You may complete independent text and structural work while the result is pending. When regeneration is needed, the old output cannot prove this run completed; there should be a new result with a task record.
- Start downstream work only after the upstream result is truly ready and the user has confirmed this stage's result; the assistant's self-assessment cannot replace user acceptance.
- Editing a prompt while a run is in progress does not change the submitted request. To include the edit in the next run, wait for the current task to end or the user to cancel it.
- If only the prompt changed this round, existing media is still the old version; distinguish "edit complete" from "generation status" when reporting.

## 6. Example: three shots form one video segment

Assume the confirmed complete short script is "Lin Ning pushes the door open and enters the room, finds the letter on the table, opens the envelope, and then freezes", with no dialogue.

1. Extract Lin Ning, the room and the letter from the script; reuse existing qualified entities and media, create or update missing entity files, and show the character reference sheet, the scene image without people and the prop image. Wait for confirmation.
2. Treat this continuous event as "Scene 01 · Segment 01" with three internal shots: a medium tracking shot following him into the room, a close-up discovering the letter, and a fixed medium close shot observing his reaction after opening it. Keep all three shots in one generation node.
3. Read the node XML of the same kind, create one "Scene 01 · Segment 01 · Video" node, reference the three confirmed assets, and write the media definitions, complete action and ambient sound of the three shots, and applicable style constraints in the selected prompt format. Mount the node on the canvas.
4. Show the node's model, mode, duration, aspect ratio, sound, references and the full prompt. After the user approves the compute plan and runs the node, check the task result. When the actual segment is ready, show it and ask for adjustments.
5. Use `moveCanvasNodes` for local layout and `setCanvasViewport` to frame the result. Multiple segments are not automatically connected in chronological order; when unedited, deliver them clearly as video segments.

## 7. Verify the canvas delivery

When finished, use `getCanvas` for the layout and `semantic_query` diagnostics for the changed source files. Verify affected objects, prompts, references and results. Do not turn delivery verification into a default rearrangement of the whole canvas.

Report separately what content was written, what references were established, what generation the user submitted, what new outputs exist, what has been viewed and accepted, and what has been composited. Titles or positions cannot replace content verification.