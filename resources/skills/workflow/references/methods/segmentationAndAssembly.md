# Segmentation and assembly

For S0 duration estimation and S4 shot splitting: how many generations a story needs, how many shots each holds, at which second it cuts, and how the pieces join across clips. How each shot's picture is decided and how blocks are ordered are not covered here.

The 11-column storyboard table belongs to skill `storyboard-shot`. This method owns form, duration and clip count, segment and shot boundaries, shot cards, single-versus-multiple-shot decisions, cut-point discipline, planned start and end states, assembly structure, and constants. Continuity owners: skill `continuity` (story events, states, flashbacks, approved changes, actual-versus-intent conflicts; adjacent pose, contact, camera motion, handover state, next opening pose) and skill `visual-review` (inspecting actual frames and sampled clips); skill `long-video-chaining` owns multi-segment tail-frame and first-frame decisions. Load them directly when their dimension is in scope; pointers are conditional.

## 1. Decide the form first

How many actions the user gives: one = **single shot**; a back-and-forth dialogue = **scene**; a full setup, development, turn, and resolution = **sequence**. Getting the form wrong makes everything after it rework.

## 2. Estimate duration and clip count

**Duration = sum of components + maximum of parallel parts + sequential chaining**, not character count times a coefficient. Estimate five components: saying the dialogue, completing the action, recognizing on-screen information, the reaction pause, and the transition. Overlapping parts take the maximum; parts that must be watched before reacting add in sequence. With only a synopsis, estimate a range from visible beats (`△`, dialogue line, and sound-source marker each count as one beat; line character counts exclude punctuation and parentheses) using this starting table and state the assumption:

| Film length | Visible beats | Line character limit (approx.) |
|---|---|---|
| 60 seconds | 12–24 | 300 |
| 90 seconds | 18–36 | 440 |
| 120 seconds | 24–48 | 580 |
| 180 seconds | 36–72 | 850 |
| 240 seconds | 48–96 | 1100 |

If the beats are below the range, usually some scene was written as one sentence; if above, check whether scenes are rushed. Including `△`, a 60–120 second vertical short-drama episode commonly runs 300–550 characters (dialogue about 60–70%), and a 90–180 second motion comic commonly runs 400–750.

Record four durations separately: time the story needs, the model's per-generation cap, total duration of generated material, and final edit duration.

**Rhythm before pictures.** For each scene, first write its header (skill `storyboard-shot`), then work in this order, because a picture written for the wrong length is written twice:

1. **Dramatic beats**: what changes, in order.
2. **Audio duration**: with external voice (narration, dubbed comic drama), measure a scratch reading or an authorized scratch TTS; with native audio, check that the line fits its shot at roughly 4–5 Chinese characters per second plus breath and reaction. Mark each figure measured or estimated.
3. **Shot durations**: lock them from beats and audio.
4. **Rows**: write the 11 columns, including opening and ending states.

**Storyboard the whole episode first, then group into clips.** Write the episode storyboard scene by scene, then group rows into clips at the boundaries of section 3; do not first decide "6 clips × 15 seconds" and spread content evenly. **After the storyboard, add up shots once**; if total differs from episode duration by more than ten percent, delete or merge shots on the spot. Once clip grouping is fixed, return to the asset table and resolve items pending on clip count.

**Minimum clip count = ⌈total duration ÷ per-generation cap⌉.** Use it for the budget; the real count follows from the storyboard and is usually higher. The cap follows the chosen model's capability (platform UI or model docs); changing models changes only the cap, not the formula.

- The action and dialogue of its rows set a clip's duration, not the cap. A clip shorter than the cap is normal; stretching it leaves the model time to invent something.
- Keep rows that share one continuous moment in one clip while they fit under the cap, because every extra clip rebuilds the world.
- When a clip falls below the model's per-generation minimum (commonly 4 seconds), merge it with a neighboring row or add real content—a reaction, a detail insert, a brief pause—not slowed action.
- Set generation duration to the sum of the clip's rows, write shot changes in the body, and do not rely on automatic multi-shot switching.

## 3. A segment is the generation unit, a shot is the viewing unit

A scene carries continuous drama; a segment, or clip, is one generation; a shot is the viewing unit inside it. **One clip = one generation node = 1–N storyboard rows**: rows with the same node ID in `片段/生成方式` share one prompt and one generation, so do not create one node per row by default.

**Choose segment boundaries at four places**: an action result, a turn-taking reaction, an information reveal, a change of stage goal. Do not mechanically fill the cap; keep a complete handover, contact, or decisive reaction inside one generation where possible (end after B finishes reading and looks up, not at "the hand has just touched the letter" jumping to "already read").

**Dialogue clips**: a long line spoken to camera or in a clear frontal view with visible lips gets its own clip, so lip sync can be rerun alone; as a starting value, long means about 4 seconds of speech. Continuous action, reactions, and rapid short exchanges stay together in one clip, because splitting them rebuilds the space and breaks the timing between people.

**The storyboard settles only on text and shot numbers.** Multi-reference direct generation takes asset images plus text, with no first-frame image in between; do not produce a first-frame image for every segment first.

## 4. Shot card: what each shot must answer

The four groups below are a way to think about the 11 storyboard columns, not a second table:

| Group | Columns | What it settles |
|---|---|---|
| **Material** | 开始状态, 画面与动作, 台词/声音, 关联资产 | Place and time, everyone in frame and their state, props, action in 1–3 sentences, original dialogue |
| **Direction** | 画面任务, 结束状态 | The goal in one sentence; what the character does to get it, one verb (interrogate, expose, humiliate); what changes from start to end |
| **Camera** | 镜头 | Shot size, angle, movement |
| **Editing** | 镜号, 片段/生成方式, 时长, 接上一镜 | Which clip holds the shot, how long it runs, how it joins its neighbors |

Material and camera can be filled from the material; **an incomplete direction group is the real problem**—without a goal or task, this prompt cannot be written. **Every shot must answer "what changed"**: one sentence for start, one for end (the storyboard's opening and ending state); if the same, cut the shot. **One speaker, one split point**: one person speaks one line per shot and the answer goes into the next shot. Two-person exchanges use shot–reverse-shot: put both camera positions in the same clip as two rows instead of squeezing two lines into one shot.

## 5. Some things need a content change, not a prompt change

If the model cannot shoot it, wording is not the problem. Fix these four at storyboard stage: **turn transitional action into a state** ("mid-throw, arm already extended, weight already shifted onto the front foot" works; "reaches into the bag, pulls it out, swings it up" collapses); **split two big actions in one shot** (door-break gets its own shot at the front of the chain, walking up gets another); **total action must not exceed available duration** (20 seconds of action in 8 seconds produces mush); **change the approach when more than 15 people share the frame** (crowd as one asset, a few supporting characters in the foreground, "bodies fill the edges of the frame", no headcount).

## 6. Single shot or multiple shots

First ask "can one camera position shoot it?". If yes and none of the reasons below apply, it is a single shot. Reasons to go multi-shot: the user asks for cuts or montage; insert shots or shot–reverse-shot; one camera position cannot hold the action; a key detail needs a close-up; two simultaneous reactions need different angles; one scene needs geography, reaction, and detail at once; trailer-style, fragmented, memory, dream, impact, or beat-cut editing. "It would look better cut" does not count; "impact" and "beat" must point to specific seconds and actions. Write multiple shots in one clip with internal hard cuts; do not split them into several generations—splitting creates a new world each time.

**Clips of 15–30 seconds are not the default**, even when the model allows them: the scene sets the length, and one failure in a long clip costs all of it. Merge rows into a longer multi-shot clip only when every condition can be checked in the storyboard or the ledger:

- no complex body contact, no prop handover, and no new face entering;
- no time jump inside the clip;
- every internal hard cut has its timestamp fixed and written in the clip, in the notation of the active format file;
- similar shot types have no recent consecutive failures in the generation-attempt ledger (`references/methods/canvasAndDelivery.md` section 5). With too few attempts to tell, mark this unknown and run a small pilot of one clip first.

## 7. Cut-point discipline

- **Fix every cut point before writing**: the row durations of a clip give its cut seconds (3.5 s + 3 s + 1.5 s puts cuts at 3.5 s and 6.5 s), and a cut that is not planned will be invented by the model. How a cut or a time inside a shot is written follows the active format file under `references/methods/formatRules/`.
- **Cut in the middle of an action, on the frame where it is not yet complete**; cutting at a still point looks like a jump. Serialized drama's episode-end cliffhanger stops at the peak of suspense (hand suspended mid-air, half a truth revealed, pupils contracted and held for 0.5 seconds for editing margin) and writes no deflating closing beat; group the key cliffhanger shot separately from the preceding transition so hook strength can be revised alone.
- **Rest at the tail, not at the head**: action completes 0.5 seconds before the end, and the action of a clip that follows another starts with its first frame. A rest on both sides of a join stands still for a second unless the user trims it (section 11). Leave 0.5 seconds at the head only in the film's first clip, or in every clip when the user plans to trim them. **Exception: the opening shot of episode 1 in a vertical short drama or AI comic drama has no rest at the head**; its action or conflict is already under way in frame 0, because viewers decide in the first second whether to stay.
- Write no fades, dissolves, or transition effects, only hard cuts.

## 8. Start and end state: the first second full, the ending fixed

Without a fixed start state, the model spends budget on a pretty empty shot and brings characters in late and randomly placed. Every clip needs an **opening state**: everyone already present and in position, who is where, facing what, what is in their hands, what is already moving, followed by the lock sentence "all subjects are in position; no one else enters frame afterwards." (When the plot requires an entrance, state its moment and direction.) A clip with a bound first frame follows the input-mode rule of skill `video-prompting`: that picture already shows the opening, so the prompt only anchors it.

Every clip also needs an **ending state**, written in the same terms as the opening: who is where, facing what, what is in their hands, who touches whom and where. The action completes before the tail margin of section 7 and that pose is held to the final frame; when the next clip cuts on the action, state the phase the movement has reached instead. The next clip opens from this frame, and an unstated ending lets the model turn people, let go, or start something new.

- When an adopted opening image or previous clip exists, inspect the actual frame first with skill `visual-review` (reuse visible correctly mapped images; request only missing or ambiguous frames) and skill `continuity` for state matching, then write opening pose and state from that visible state; if no real media exists, write the planned state and mark it planned.
- The first shot of a multi-shot clip inside the film may use 0.5–1 second of settling: wider shot, everyone in position, no dialogue, no action. The episode 1 opening of section 7 never does.
- When continuing from the previous scene, write the tail of the previous scene's dialogue into the start of this paragraph so lip sync and tone connect.
- For a single person with no coordination, text alone is enough; for multi-person coordination where blocking must be reproduced, a separate blocking diagram on a white background (figures and legend only, no grid or texture) may be produced—a diagram, not a first frame, and not a scene reference.
- For story events, persistent/temporary states, flashbacks, approved changes, and actual-versus-intent conflicts, use skill `continuity`.

## 9. Continuity across clips

**Every clip is a sealed file**: the model has no memory of the previous clip. When splitting into clips, rewrite light direction, lens, clothing, injuries, props, and orientation in each, and never write "continued from the previous clip", "same as above", or "continue". Before any real video exists, write expected start and end states from the script and mark them planned.

Once actual clips exist, inspect the actual opening image and previous adopted ending with skill `visual-review` (sample adaptively at the motion boundary and report uncertainty; sparse frames do not prove smoothness, and the sampled ending is the last inspected state, not assumed true end). Match the next clip's opening pose, facing, hands and contact, support foot when visible or uncertain, camera motion, gaze and reaction, light, and geography to the sampled ending with skill `continuity`; if actual footage conflicts with script or storyboard intent, follow the `continuity` conflict rule (match a valid observed state or flag an approved repair; do not auto-adopt a clear identity drift or plot mistake).

Account for every cut by group: **People** (characters present, eye-line targets, left/right relationships, emotional progress); **Place** (scene geography, screen direction, light direction); **Objects and states** (clothing, injuries, props, hand states, blood, snow, mud, sweat, water, fire, smoke, object states); **Not allowed** (action reset, teleporting, changing landmark distances without motive, extra people or objects after a cut).

For each shot keep first-frame occupants, who is on which side and how far from whom, eye line and body facing, landmark adjacency, and what must not have changed after the cut explicit; tying a person to a door frame, pillar, or table edge prevents the whole space from drifting with them. Detailed handover, next-pose, camera-motion, lighting matching, and story-state recovery rules are in skill `continuity`.

For the previous clip's tail frame, the per-clip first-frame versus reference decision, clean handover-frame selection, image-gen re-anchoring bridges, and `sequence` versus `first-frame` wiring, use skill `long-video-chaining` for uninterrupted same-camera continuations and multi-segment chaining.

## 10. Constants first

Anything that must be identical across two or more prompts is written as a verbatim constant at project level before work starts: appearance descriptions, spatial maps, the lighting contract, voice, commonly used lock sentences (the style section does not go into video prompts; reference images carry it). One test: it must be exactly the same in more than one shot; what you cannot answer does not go into a constant.

Write constants in one fixed place—a production notes document under `docs/` in the Library—not `AGENTS.md` (only the style entity ID and workflow preferences); per shot change only action, timeline, camera position, viewing angle, and shot-specific locks, and paste the rest verbatim. Changing wording resamples: the same character's clothing, hair color, and accent differ subtly between adjacent shots, and the audience cannot say what is odd, only that it "is not the same film".

## 11. Assemble film

Assemble film (`拼接成片`) joins the adopted videos of one canvas in shot order. The user operates it; you name the clip and the time.

- **Trim**: each clip has a `Trim` (`裁剪`) button with `Start` and `End` points, moved by one frame or 100 ms. Preview and the generated film use the trims, and the source file stays unchanged. Trims are lost when the user switches projects, closes the app, or adopts another video for the shot, so trim just before generating the film.
- **Duplicate frame**: when a clip's `first-frame` is the previous clip's `#last`, the row suggests `Trim 1 duplicate frame` (`裁掉首部 1 帧重复`), which cuts one frame from its head. The suggestion comes from the input link, not from comparing pictures.
- **Seam review**: the Seam inspection dialog (`seam_review`, `接缝检查`), opened with `Inspect seams` on a selected video card, shows the last frame of one shot beside the first frame of the next and can play the join. It is a dialog for the user, not a tool; you inspect the same frames as skill `visual-review` describes.
- **Subtitles**: `Export Subtitles (.srt)` (`导出字幕 (.srt)`) writes the dialogue of the selected clips to an `.srt` file. It reads the storyboard row with the same node ID, or the dialogue in the video prompt when there is no row, so keep `片段/生成方式` and `台词/声音` accurate. Timing is estimated from trims and row durations; ask the user to check it against the film.
