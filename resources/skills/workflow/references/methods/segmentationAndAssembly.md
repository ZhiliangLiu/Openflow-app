# Segmentation and assembly

For S0 duration estimation and S4 shot splitting: how many generations a story needs, how many shots each holds, at which second it cuts, and how the pieces join across clips. How each shot's picture is decided, and how blocks are ordered, are not covered here.

This method owns form, duration and clip count, segment and shot boundaries, shot cards, single-versus-multiple-shot decisions, cut-point discipline, planned start states, assembly structure, and constants. Standalone continuity owners: `narrative-continuity` (story events, persistent/temporary states, flashbacks, approved changes, actual-versus-intent conflicts), `shot-continuity` (adjacent pose, contact, camera motion, handover state, next opening pose), `video-analysis` (read-only sampling and movement inference from actual clips); load them directly when their dimension is in scope as conditional pointers, not recursive prerequisites.

## 1. Decide the form first

How many actions the user gives: one = **single shot**; a back-and-forth dialogue = **scene**; a full setup, development, turn, and resolution = **sequence**. Getting the form wrong makes everything after it rework.

## 2. Estimate duration and clip count

**Duration = sum of components + maximum of parallel parts + sequential chaining**, not character count times a coefficient. Estimate five components: saying the dialogue, completing the action, recognising on-screen information, the reaction pause, and the transition. Overlapping parts take the maximum; parts that must be watched before reacting add in sequence. With only a synopsis, estimate a range from visible beats (`△` action lines and dialogue lines each count as one beat) using the visible-beat table in [script](formatRules/script.md) section 7 and state the assumption.

Record four durations separately, never derived from one another: time the story needs, the model's per-generation cap, total duration of generated material, and final edit duration.

**Storyboard the whole episode first, then group into clips.** Estimate each shot's seconds scene by scene and write the episode storyboard, then group into clips by the per-generation cap; do not first decide "6 clips × 15 seconds" and spread content evenly. **After the storyboard, add up shots once to check total length**; if it differs from the set episode duration by more than ten percent, delete or merge shots on the spot instead of correcting later while writing prompts. Once clip grouping is fixed, return to the asset table and resolve items left pending on clip count.

**Clip count = ⌈total duration ÷ per-generation cap⌉.** The cap follows the chosen model's capability (platform UI or model docs); changing models changes only the cap, not the formula. This is a budget formula, not a quality formula: it answers "how many generations", not "how finely to cut".

- Fill the first n−1 clips to the cap and let the last take the remainder; if the remainder is shorter than the model's per-generation minimum (commonly 4 seconds), switch to even division.
- Split only at the cap: 70 seconds at a 30-second cap is 30 + 30 + 10, not 25 + 25 + 20—every extra cut rebuilds the world once more.
- When a clip is under the cap, fill it with real content—reverse shots, detail inserts, environment coverage, a brief pause—not slowed action.
- Set the generation duration to what the clip actually needs, write shot changes in the body, and do not rely on the platform's automatic multi-shot switch.

Splitting three shots of the same scene into three clips costs three restarts, three relights, and three face changes.

## 3. A segment is the generation unit, a shot is the viewing unit

A scene carries continuous drama; a segment is one generation; a shot is the viewing unit inside a segment. One segment may hold several shots sharing one prompt, one video node, and one generation; do not create one node per storyboard row.

**Choose segment boundaries at four places**: an action result, a turn-taking reaction, an information reveal, a change of stage goal. Do not mechanically fill the model's cap; keep a complete handover, contact, or decisive reaction inside one generation where possible (end after B finishes reading and looks up, not at "the hand has just touched the letter" jumping to "already read").

**The storyboard settles only on text and shot numbers.** Multi-reference direct generation takes asset images plus text, with no first-frame image in between; do not produce a first-frame image for every segment first.

## 4. Shot card: what each shot must answer

A shot fills four columns: **Material** (location, interior/exterior, time, everyone in frame and state, props, action in 1–3 sentences, original dialogue, seconds); **Direction** (this shot's goal in one sentence; task—what the character does to get what they want, one verb: interrogate, expose, humiliate; change—what changes from start to end; blocking; performance); **Camera** (shot size, focal length, camera position, movement); **Editing** (cut-point seconds, relationship to preceding and following shots).

Material and camera can be filled from the material; **an incomplete direction column is the real problem**—without a goal or task, this prompt cannot be written. **Every shot must answer "what changed"**: one sentence for start, one for end; if the same, cut the shot. **One speaker, one split point**: one person speaks one line per shot and the answer goes into the next shot. Two-person exchanges use shot–reverse-shot: put both camera positions in the same clip's cut-point table instead of squeezing two lines into one shot.

## 5. Some things need a content change, not a prompt change

If the model cannot shoot it, the wording is not the problem. Fix these four at storyboard stage: **turn transitional action into a state** ("mid-throw, arm already extended, weight already shifted onto the front foot" works; "reaches into the bag, pulls it out, swings it up" collapses); **split two big actions in one shot** (door-break gets its own shot at the front of the chain, walking up gets another); **total action must not exceed available duration** (20 seconds of action in 8 seconds produces mush); **change the approach when more than 15 people share the frame** (crowd as one asset, a few supporting characters in the foreground, "bodies fill the edges of the frame", no headcount).

## 6. Single shot or multiple shots

First ask "can one camera position shoot it?". If yes and none of the reasons below apply, it is a single shot. Reasons to go multi-shot: the user asks for cuts or a montage; insert shots or shot–reverse-shot; one camera position cannot hold the action; a key detail needs a close-up; two simultaneous reactions must be seen from different angles; one scene needs geography, reaction, and detail at once; trailer-style, fragmented, memory, dream, impact, or beat-cut editing. "It would look better cut" does not count; "impact" and "beat" must point to specific seconds and actions. Write multiple shots in one clip with internal hard cuts; do not split them into several generations—splitting creates a new world each time.

## 7. Cut-point discipline

- **List every cut point in absolute seconds**: "hard cut at 0.0 s / 3.5 s / 6.5 s"; every second outside the table will be invented by the model. Add the lock: "every camera change is in this cut-point table and lands on its second."
- **Cut in the middle of an action, on the frame where it is not yet complete**; cutting at a still point looks like a jump. Serialised drama's episode-end cliffhanger stops at the peak of suspense (a hand suspended mid-air, half a truth just revealed, pupils contracted and held for 0.5 seconds for editing margin) and writes no deflating closing beat; group the key cliffhanger shot separately from the preceding transition so hook strength can be revised alone.
- **Leave 0.5 seconds at the head and tail of each clip**: action starts after 0.5 seconds and completes 0.5 seconds before the end, leaving editing room.
- Do not describe cut points with "then / next / afterwards"; write no fades, dissolves, or transition effects, only hard cuts.

## 8. Start state: the first second must be full

Without a fixed start state, the model spends its budget on a pretty empty shot and brings characters in late and randomly placed. Every clip needs an **opening state** paragraph: everyone already present and in position, who is where, facing what, what is in their hands, what is already moving, followed by the lock sentence "all subjects are in position; no one else enters frame afterwards." (When the plot requires an entrance, state the second and direction.)

- When an adopted opening image or previous clip exists, inspect the actual frame first (use `shot-continuity` and `video-analysis` when those dimensions are in scope, reusing current labelled images and requesting only missing, stale, or ambiguous frames) and write opening pose and state from that visible state; if no real media exists, write the planned state and mark it planned. Do not treat script intent as observed footage.
- The first shot of a multi-shot clip may use 0.5–1 second of settling: wider shot, everyone in position, no dialogue, no action.
- When continuing from the previous scene, write the tail of the previous scene's dialogue into the start of this paragraph so lip sync and tone connect.
- For a single person with no coordination, text alone is enough; for multi-person coordination where blocking must be reproduced, you may produce a separate blocking diagram on a white background (figures and legend only, no grid or texture)—a diagram, not a first frame, and not a scene reference.
- For story events, persistent/temporary states, flashbacks, approved changes, and actual-versus-intent conflicts, use `narrative-continuity` when that scope applies.

## 9. Continuity across clips

**Every clip is a sealed file**: the model has no memory of the previous clip. When splitting into clips, rewrite light direction, lens, clothing, injuries, props, and orientation in each, and never write "continued from the previous clip", "same as above", or "continue". Before any real video exists, write expected start and end states from the script and mark them planned.

Once actual clips exist, inspect the actual opening image and the previous adopted ending with `video-analysis` (`view_reference` with 1–8 unbraced addresses, `canvas` for local nodes, adaptive percentages then closer samples at the motion boundary, no blind `#last`, uncertainty reported; sparse frames do not prove smoothness, and the sampled ending is the last inspected state, not assumed true end). Match the next clip's opening pose, facing, hands and contact, support foot when visible or uncertain, camera motion, gaze and reaction, light, and geography to the sampled ending with `shot-continuity`; if actual footage conflicts with script or storyboard intent, follow the `narrative-continuity` conflict rule (match a valid observed state or flag an approved repair; do not auto-adopt a clear identity drift or plot mistake). If a clean handover frame is earlier than the outgoing clip's final frame, trim the outgoing clip at that handover or state the intentional overlap so there is no temporal jump.

Account for every cut by group: **People** (characters present, eye-line targets, left/right relationships, emotional progress); **Place** (scene geography, screen direction, light direction); **Objects and states** (clothing, injuries, props, hand states, blood, snow, mud, sweat, water, fire, smoke, object states); **Not allowed** (action reset, teleporting, changing landmark distances without motive, extra people or objects after a cut).

For each shot keep first-frame occupants, who is on which side and how far from whom, eye line and body facing, landmark adjacency, and what must not have changed after the cut explicit; tying a person to a door frame, pillar, or table edge prevents the whole space from drifting with them. Detailed handover, next-pose, camera-motion, and lighting matching rules are in `shot-continuity`; story-state recovery is in `narrative-continuity`.

Using the previous tail frame as the next first frame is the exception, not the default: by default bind the tail frame as an ordinary reference for scene layout, blocking, wardrobe, lighting, and colour continuity, plus canonical portraits for identity. Use `first-frame` only from a composed verified opening still, or from a tail or handover frame passing all three continuous-take conditions in [long-video-chaining](../../../long-video-chaining/SKILL.md) (same camera setup with no cut or time jump; every face identifiable anywhere in the next clip already identifiable in that frame; sharp frame with no heavy blur, smear, morphing, or compression damage). Follow that skill for per-clip face inventory, schema-gated exceptions for a new face, clean handover-frame selection, image-gen re-anchoring bridges, and `sequence` vs `first-frame` wiring.

## 10. Constants first

Anything that must be identical across two or more prompts is written as a verbatim constant at project level before work starts: appearance descriptions, spatial maps, the lighting contract, voice, commonly used lock sentences (the style section does not go into video prompts; reference images carry it). One test: it must be exactly the same in more than one shot; what you cannot answer does not go into a constant.

Write constants in one fixed place—a production notes document under `docs/` in the Library—not `AGENTS.md` (only the style entity ID and preferences); per shot change only action, timeline, camera position, viewing angle, and shot-specific locks, and paste the rest verbatim. Changing wording resamples: the same character's clothing, hair colour, and accent differ subtly between adjacent shots, and the audience cannot say what is odd, only that it "is not the same film".
