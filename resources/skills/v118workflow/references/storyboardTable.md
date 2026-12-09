# Single-episode storyboard table and review

Turn only the confirmed script and director's plan into an executable storyboard. For operations see [canvasOperations.md](canvasOperations.md).

Before starting, read [Shot design, performance and review knowledge](knowledge/shotCraft.md) in full and the confirmed type in [Narrative genres](knowledge/narrativeGenres.md), re-read the type method the director's plan adopted, and actually use its shot size/angle/camera movement, spatial continuity, dialogue timing, information release and problem grading methods on this episode. Where style expression is involved, consult only the confirmed entries in [Visual style](knowledge/visualStyles.md); never add examples from the knowledge files to the plot.

## Inputs and destinations

- The official script comes from `画布/剧本.json`; the director's plan comes from the current episode canvas, for example `画布/分集/第001集.json`.
- Available assets and confirmed images come from `画布/资产.json`; check the real node references, base states and derived states.
- The complete storyboard table, review problems and confirmation record are saved on the current episode canvas; do not modify the official script or generate media here.
- When an input that affects later execution is missing, record the gap and return to the corresponding stage; never fabricate asset IDs or treat a missing image as an existing one.

When the user has chosen partial generation or skipping derived assets, follow [Derived handover rules](deriveAssets.md#handoff-after-partial-generation-or-skipping) to distinguish usable images from not-yet-generated states. You may keep the complete storyboard draft and the required states, but references list only really available versions; mark affected shots as waiting for assets, do not judge the whole draft production-ready, and do not restart generation the user has skipped.

Model capabilities can be queried through an existing video node's `node:getConfig`. When no capability can be queried yet, write the planning draft to the 15-second specification and mark it "pending model verification"; do not create a whole batch of media nodes early just to check parameters; before converting to production nodes you must complete the model/mode confirmation, and if duration or reference limits conflict, revise the affected shots and reconfirm.

## Splitting method

1. Cover scenes and key events in the order of the confirmed script, and turn the emotional moments, consistency anchors and confirmed transitions in the director's plan into shots.
2. Divide segments at emotional turns, action passages or speaker changes; the per-segment cap is the smaller of v1.1.8's 15 seconds and the current model's cap.
3. When reproducing the v1.1.8 SOP, estimate by default at the execution layer's coarse 4 characters per second, then add the necessary pauses and about 1 second of head-and-tail margin in total according to the old review convention. The 3/2 characters per second in the shot knowledge is an optional method for slow performance; when the user already has speaking-rate/performance requirements, keep them, otherwise first show their effect on shot length and segment count and confirm, and do not silently change the default convention. If the lines really cannot be read in time, still report it and adjust the plan; do not delete words or ignore pauses to force them into the duration.
4. When a long dialogue line or VO in a segment exceeds 20 characters, prefer splitting it into consecutive shots at semantic pauses and changing shot size/angle, and use a listener reaction shot to carry the voice.
5. Keep semantics that cannot be cut intact and carry them with action progression or camera movement; if it exceeds the segment capacity, re-divide the segments, and do not stretch the duration statically.
6. Choose shot size, viewing angle and camera movement according to the information this shot must convey, and state the crop range, opening framing, path and ending framing; write visible action, posture, expression and state changes in the picture description, and let confirmed assets carry a character's inherent appearance.
7. Establish each scene's baseline for left/right and front/back positions, facing, eye lines and held objects, and state the reason for any blocking change or crossing the line. Keep on-screen characters at an understandable position in adjacent shots or segments, and do not force the whole cast into a close-up; state how action, emotion, eye line or sound carries over between adjacent segments.
8. Keep dialogue, OS, VO, system announcements and on-screen text that must be conveyed word for word, and mark their source; do not add dialogue or plot beyond the script.
9. Write concrete ambience and action sounds as needed, and do not add music on your own; reuse the scene image and do not write conflicting light and shadow.

## Output format

Organise by "scene → segment → shot", put asset references at segment level, and use the current host's actual canvas/node identifiers.

```markdown
## 场1：场景名 ｜ 参演角色：角色A、角色B
### 片段1（约10s）
引用资产名称：角色A、角色B、场景
引用资产：对应的真实画布/节点引用
| 序号 | 画面描述 | 时长 | 景别 | 运镜 | 台词 | 音效 |
|---|---|---|---|---|---|---|
```

The seven columns of that table are, in order: index, picture description, duration, shot size, camera movement, dialogue and sound effect.
Facing, spatial relationships and action go into the picture description; the separate columns removed in the old version are not required.
Each shot's duration is an explicit number, a segment's duration equals the sum of its shots' durations, and shot numbers stay continuous with clear scene boundaries.
Within one segment, a character uses the base state or derived state that matches the plot; do not mistake a parent version and its child variant for two different people.

Add the necessary design rationale to the existing storyboard notes of this episode: why a key shot uses that shot size/camera movement, which existing information the shot lets the audience know or not yet know, how the genre beat is expressed, the character count of a long line and the estimated speaking rate/pauses, each scene's spatial baseline and change points, and the state at a segment's end moving into the next segment's start. Mark ungenerated end states as planned; these are readable notes and do not add tool schema fields or change the seven-column table structure.

## Review after writing

1. Read the actual storyboard table back from the canvas and compare it with the official script, the director's plan and the asset sources; do not review only a chat summary.
2. Check that dialogue is unchanged, all scene events are covered, the order is correct and every required field of every shot is present.
3. Check that asset references are real, that identifiable characters are correctly associated with scenes, that derived states are used in line with the plot, and that no usable image is invented.
4. Following the shot knowledge, check total shot length, segment caps, dialogue capacity, performance rhythm and spatial/action continuity; items that violate execution capability must be pointed out explicitly, and the old single-shot 8-second / long-take 12-second heuristic must not be treated as a guarantee of the current model.
5. The report lists problems only, locating scene/segment/shot number for each item by severity (major/medium/minor) and attaching the actual text or reference, the impact and a suggested fix; write the report back to this episode and do not change the confirmed script yourself. The old A/B/C/D overview is optional and cannot replace evidence or user confirmation.

## Confirmation points

Show the storyboard table and the problem report to the user and record the specific scope of "pass / fix specified items / redo" (通过 / 指定修复 / 重做).
After fixes, read back and check the affected parts; after the user confirms, save the record and then stop this stage.
Without storyboard-table confirmation, do not create an executable media batch or start storyboard image or video generation.
For sources and differences from the old table structure see [sourceMap.md](sourceMap.md).
