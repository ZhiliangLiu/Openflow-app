# Video preparation, generation and acceptance

This flow has three independent confirmation stops and cannot be passed all at once. All outputs stay in the current episode canvas, for example `画布/分集/第001集.json`.
For specific nodes, tool discovery, status and file operations, see [canvasOperations.md](canvasOperations.md).

Before preparation, read [Video modes, model templates and sound knowledge](knowledge/videoPromptCraft.md): first read the mode selection and common constraints, then read in full the actually applicable Seedance three-part, Wan single-first-frame, generic first-frame/first-last-frame or generic multi-reference template for this pass, and finally read this episode's record and acceptance. Do not take only the template name; you must actually fill in this episode's original shot numbers, actions, lines, sound and real references. For style, check only the confirmed entries in [Visual styles](knowledge/visualStyles.md); when timing or continuity is in doubt, reread the corresponding part of [Shot knowledge](knowledge/shotCraft.md).

## 1. Video preparation

The input is the confirmed storyboard table, production units, adopted asset images, and the confirmed storyboard images required by the selected route.
Formal lines are governed by `画布/剧本.json`; asset references come from `画布/资产.json`; do not create new formal asset copies.

1. Read the inputs, reference counts, durations, resolutions, aspect ratios, audio and modes actually supported by the current video model; do not force Seedance.
2. Plain-text multi-reference prepares one video per segment; the first-frame route prepares one video per shot, and adds the last frame only when it is supported and first-last frames have been selected.
3. Unit duration is jointly constrained by v1.1.8's 15-second upper limit and the current model's upper limit; for incompatible discrete durations or inputs, return to the storyboard/mode confirmation.
4. Select the applicable template in the knowledge file according to the actual model/input mode, and write a complete execution prompt for each unit: subject and scene, original shot numbers and all sub-shots, action start and end states, camera movement, timing, complete lines and concrete sound effects. If the template requires a single continuous shot but there are confirmed multiple shots, return to the storyboard/mode confirmation; do not delete shots to fit the format.
5. Keep lines in their original language and original text, and distinguish dialogue, OS and VO; only the speaker does the corresponding lip movement, and narration must not automatically become a character opening their mouth.
6. Establish reference markers according to the current host's `{{ref N}}` and the real media input order, and check the adaptation mapping; do not treat the old `@图N` or XML as a universal protocol; note the actual purpose of images, videos and audio separately, do not fabricate composition references when storyboard images are missing, and do not lose real asset references because of that.
7. When images are missing, audio is unsupported or references exceed the limit, adjust the plan and confirm first; do not drop the input and generate directly.
8. After writing the video nodes and notes, read them back and check shot/segment numbers, order, prompts, durations, actual media inputs and existing output baseline; the template body contains only execution content, and review comments stay in readable notes.

In the existing production notes of this episode, save the template selection and reasons, model/mode, complete execution prompt, original shot number mapping, lines/OS/VO with speakers and lip movement, voice basis, reference source version and actual input mapping, start and end states and continuity before and after. Do not fabricate audio references without real sound samples, do not promise dialogue/voice generation without audio capability; do not add new formal asset copies here.

**Stop A: preparation confirmation.** Show the prompts, model/mode, parameters, unit count and scope, and wait for the user to confirm or revise.
Write the confirmed scope back to this episode's canvas and stop; confirmation of the prepared content does not automatically equal authorization to start generation.

## 2. Video generation

Entry condition: preparation has been approved, and a generation instruction has been obtained for this batch of videos; the same explicit authorization scope is not confirmed repeatedly.

1. Read back the preparation result to ensure the generation target and authorization scope are still consistent; parameter changes must not take effect silently.
2. Start the confirmed scope through the real-time discovered node tools, and keep old candidates and existing adopted versions.
3. Record the actual node/task identifiers and 「生成中」 (generating). Follow the [status check timing](../../workflow/references/methods/canvasAndDelivery.md#7-checking-generation-status).
4. After switching canvases, use the recorded identifiers at the next applicable check. Verify the result before any retry.
5. On success, read back the video output and open it for verification; on failure, record the corresponding unit and reason; a successful request does not equal a successful video.
6. Write success, failure and still-in-progress back to this episode separately; incomplete items do not count as delivered.

**Stop B: generation result confirmation.** Show playable candidates and the failure scope, and wait for the user to decide on acceptance, partial retry or modification.
Without an explicit instruction, do not automatically rerun failed items, and do not directly mark all successful candidates as adopted final clips.

## 3. Video acceptance and delivery

Entry condition: the user confirms entering acceptance or explicitly asks to select/deliver. Actually play the candidates and check against the storyboard and lines:

- Character identity, form, scene and props consistent, actions and camera conform to the confirmed storyboard, no key event missing.
- Lines complete, speakers correct, OS/VO and lip movement relationship correct, sound effects fit the scene; check audio according to actual model capabilities.
- Actual duration, aspect ratio and clarity usable, actions, scenes and emotions continuous between segments, no obvious truncation or extra tail.
- Video files readable and corresponding to the correct unit; record candidate differences, problem positions and the recommended version.

Following the acceptance method in the video knowledge, write the actually viewed evidence and problem timestamps back to this episode. When the current tools cannot play/understand video or read the audio track, ask the user to preview and report back, and keep "pending user verification"; do not pass off a readable path, success status or old output as having been watched and heard.

**Stop C: selection and delivery confirmation.** Show the per-unit acceptance comments, selection plan and order, and wait for the user to determine the adoption or redo scope.
After the user confirms, write the selection result and real video references back to this episode's canvas, and keep unselected candidates and problem records.

## Delivery boundary

By default, deliverable is the segments arranged in the confirmed order plus a list, noting episode number, shot/segment number, actual duration, file references and unresolved items.
When the user requests compositing, first verify that the current host has available compositing capability, then confirm the concrete plan; when there is no capability, deliver explicitly as segments.
Only after actually compositing, reading back the file and playing it for verification can it be called the final film of this episode; do not pass off a list or an unexecuted task as a completed export.
The legacy README mentions splice export, but that tag did not provide a production export route reusable for this purpose; do not fabricate an old API.
The delivery folder is organized and saved according to the confirmed project, and canvas nodes keep real references; do not arbitrarily move or delete generated originals.
Stop after the delivery status of this episode is written back; the next episode still follows the main flow stage by stage, and the confirmation of this episode must not be extended to all episodes.

For the boundary between the legacy workbench and the current nodes, see [sourceMap.md](sourceMap.md).
