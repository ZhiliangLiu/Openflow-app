# Segmentation and assembly

For S0 duration estimation and S4 shot splitting: how many generations a story needs, how many shots each holds, at which second it cuts, and how the pieces join across clips. How each shot's picture is decided, and how blocks are ordered, are not covered here.

This method owns form, duration and clip count, segment and shot boundaries, shot cards, single-versus-multiple-shot decisions, cut-point discipline, planned start states, assembly structure, and constants. The standalone continuity owners are the `narrative-continuity` skill (story events, persistent/temporary states, flashbacks, approved changes, actual-versus-intent conflicts), the `shot-continuity` skill (adjacent pose, contact, camera motion, handover state, next opening pose), and the `video-analysis` skill (read-only sampling and movement inference from actual previous clips). Load those directly when their dimension is in scope; these are conditional pointers, not recursive prerequisites.

## 1. Decide the form first

How many actions the user gives you: one = **single shot**; a back-and-forth dialogue = **scene**; a full setup, development, turn and resolution = **sequence**. Get the form wrong and everything after it is rework.

## 2. Estimate duration and clip count

**Duration = sum of components + maximum of parallel parts + sequential chaining**, not character count times a coefficient. Estimate five components: saying the dialogue, completing the action, recognising on-screen information, the reaction pause, and the transition. Overlapping parts that can happen while speaking take the maximum, and parts that must be watched before reacting add up in sequence.

> Worked example: the dialogue needs 12 seconds, sealing the box while talking takes 8 seconds throughout, so the overlapping part counts as 12 seconds; then reading the seal takes 4 seconds, the reaction 2 seconds and the transition 2 seconds, about 20 seconds in total. If sealing must wait until the dialogue ends, add them in sequence.

When there is only a synopsis and no detail, estimate a range from visible beats (`△` action lines and dialogue lines each count as one beat): about 12–24 beats for 60 seconds, 18–36 for 90 seconds, 24–48 for 120 seconds; state the assumption.

Record four durations separately and do not derive one from another: the time the story needs, the model's per-generation cap, the total duration of generated material, and the final edit duration.

**Storyboard the whole episode first, then group into clips.** Estimate each shot's seconds scene by scene and write the episode storyboard, then group into clips by the per-generation cap; do not first decide "6 clips × 15 seconds" and then spread the content evenly into them.

**After the storyboard is written, add up the shots once to check total length.** If it differs from the set episode duration by more than ten percent, delete or merge shots on the spot instead of correcting later while writing prompts. Once clip grouping is fixed, go back to the asset table and resolve the items left pending on clip count.

**Clip count = ⌈total duration ÷ per-generation cap⌉.** The cap follows the chosen model's capability (as shown in the platform UI or model documentation); changing models changes only the cap, not the formula. This is a budget formula, not a quality formula: it answers "how many generations" but not "how finely to cut".

- Fill the first n−1 clips to the cap and let the last take the remainder; if the remainder is shorter than the model's per-generation minimum (commonly 4 seconds), switch to even division.
- Split only at the cap: 70 seconds at a 30-second cap is 30 + 30 + 10, not 25 + 25 + 20 — every extra cut rebuilds the world once more.
- When a clip is under the cap, fill it with real content: reverse shots, detail inserts, environment coverage, a brief beat of pause; do not slow the action down.
- Set the generation duration to what the clip actually needs, write shot changes in the body, and do not rely on the platform's automatic multi-shot switch.

| Total duration | Per-generation cap | Clips | Each clip |
|---|---|---|---|
| 15 s (three shots of 4 + 5 + 6 s) | 15 s | 1 | 15 s, three shots with two hard cuts |
| 70 s | 30 s | 3 | 30 + 30 + 10 |
| 90 s | 15 s | 6 | 6 × 15 |

Splitting three shots of the same scene into three separate clips costs three restarts, three relights and three face changes.

## 3. A segment is the generation unit, a shot is the viewing unit

A scene carries continuous drama; a segment is one generation; a shot is the viewing unit inside a segment. One segment may hold several shots, sharing one prompt, one video node and one generation; do not create one node per row of the storyboard table.

**Choose segment boundaries at these four places**: an action result, a turn-taking reaction, an information reveal, a change of stage goal. Do not mechanically fill the model's cap; keep a complete handover, contact or decisive reaction inside one generation where possible.

> Example: A puts the letter on the table and B looks up after reading — end the first segment after B finishes reading and looks up, and start the second from that reached state. Cutting at "the hand has just touched the letter" and then having the next segment jump to "already read" is the negative example.

**The storyboard settles only on text and shot numbers.** Multi-reference direct generation takes asset images plus text, with no first-frame image in between; do not produce a first-frame image for every segment first.

## 4. Shot card: what each shot must answer

A shot fills four columns:

| Column | Content |
|---|---|
| Material | Location, interior/exterior, time, everyone in frame and their state, props, action in 1–3 sentences, original dialogue, seconds |
| Direction | This shot's goal (one sentence); task (what the character does to get what they want, one verb: interrogate, expose, humiliate); change (what changes from start to end); blocking; performance |
| Camera | Shot size, focal length, camera position, movement |
| Editing | Cut-point seconds, relationship to the preceding and following shots |

The material and camera columns can be filled from the material; **an incomplete direction column is the real problem** — if the goal or the task is missing, this prompt cannot be written.

- **Every shot must answer "what changed"**: one sentence for the start, one for the end; if the two are the same, cut the shot.
- **One speaker, one split point**: one person speaks one line per shot, and the answer goes into the next shot. Two-person exchanges use shot–reverse-shot: write both camera positions into the same clip's cut-point table instead of squeezing two lines into one shot.

## 5. Some things need a content change, not a prompt change

If the model cannot shoot it, the wording is not the problem. Fix these four at the storyboard stage:

- **Turn transitional action into a state**: "mid-throw, arm already extended, weight already shifted onto the front foot" works; "reaches into the bag, pulls it out, swings it up" collapses.
- **Split two big actions in one shot**: the door-break gets its own shot at the front of the action chain, and walking up gets another; otherwise the character starts dawdling as soon as they reach the door.
- **Total action must not exceed the available duration**: squeezing 20 seconds of action into 8 seconds inevitably produces mush.
- **Change the approach when more than 15 people share the frame**: make the crowd one asset, add a few supporting characters in the foreground, write "bodies fill the edges of the frame", and do not state a headcount.

## 6. Single shot or multiple shots

First ask "can one camera position shoot it?". If it can, and none of the reasons below apply, it is a single shot.

Reasons to go multi-shot: the user asks for cuts or a montage; insert shots or shot–reverse-shot; one camera position cannot hold the action; a key detail needs a close-up; two simultaneous reactions must be seen from different angles; one scene needs geography, reaction and detail at once; trailer-style, fragmented, memory, dream, impact or beat-cut editing. "It would look better cut" does not count; "impact" and "beat" must also point to specific seconds and actions.

Write multiple shots in one clip with internal hard cuts; do not split them into several generations — splitting creates a new world every time.

## 7. Cut-point discipline

- **List every cut point and write absolute seconds**: "hard cut at 0.0 s / 3.5 s / 6.5 s". Every second outside the table will be invented by the model. Add a lock at the end: "every camera change is in this cut-point table and lands on its second."
- **Cut in the middle of an action, on the frame where the action is not yet complete**; cutting at a still point looks like a jump. For a serialised drama, the episode-end cliffhanger shot stops at the peak of suspense (for example a hand suspended in mid-air, half a truth just revealed, pupils contracted and held, keeping that pose for 0.5 seconds before the end to leave editing margin) and does not write a deflating closing beat; the key episode-end cliffhanger shot should be grouped separately from the preceding transition so the hook's strength can be revised on its own.
- **Leave 0.5 seconds at the head and tail of each clip**: the action starts only after 0.5 seconds and is complete 0.5 seconds before the end, leaving room for editing.
- Do not describe cut points in the body with "then / next / afterwards"; write no fades, dissolves or transition effects at all, only hard cuts.

## 8. Start state: the first second must be full

Without a fixed start state, the model spends its budget on a pretty empty shot and then brings characters in late and randomly placed. Every clip must have an **opening state** paragraph: everyone already present and in position, who is where, facing what, what is in their hands, what is already moving, followed by the lock sentence: "all subjects are in position; no one else enters frame afterwards." (When the plot requires someone to enter, state the second and direction of entry.)

- When an adopted opening image or previous clip exists, inspect the actual frame first (use the `shot-continuity` and `video-analysis` skills when those dimensions are in scope, reusing current labelled images and requesting only missing, stale, or ambiguous frames) and write the opening pose and state from that visible state; if no real media exists, write the planned state and mark it as planned. Do not treat script intent as observed footage.
- The first shot of a multi-shot clip may use 0.5–1 second of settling: a wider shot size, everyone in position, no dialogue, no action. Do not put dialogue in this second.
- When continuing from the previous scene, write the tail of the previous scene's dialogue into the start of this paragraph so lip sync and tone connect.
- For a single person with no coordination, text alone is enough; for multi-person coordination where blocking must be reproduced, you may produce a separate blocking diagram on a white background (figures and legend only, no grid or texture). It is a diagram, not a first frame, and is not used as a scene reference.
- For story events, persistent/temporary states, flashbacks, approved changes, and conflicts between actual footage and intent, use the `narrative-continuity` skill directly when that scope applies.

## 9. Continuity across clips

**Every clip is a sealed file**: the model has no memory of the previous clip. When splitting into several clips, rewrite light direction, lens, clothing, injuries, props and orientation in each, and never write words that point back to earlier text such as "continued from the previous clip", "same as above" or "continue". Before any real video exists, write expected start and end states from the script and mark them as planned.

Once actual clips exist, inspect the actual opening image and the previous adopted ending with the `video-analysis` skill (`view_reference` with 1–8 unbraced addresses, `canvas` for local nodes, adaptive percentages then closer samples at the motion boundary, no blind `#last`, uncertainty reported; sparse frames do not prove smoothness, and the sampled ending is the last inspected state, not assumed true end). Match the next clip's opening pose, facing, hands and contact, support foot when visible or marked uncertain, camera motion, gaze and reaction, light and geography to the sampled ending with the `shot-continuity` skill; if actual footage conflicts with script or storyboard intent, follow the `narrative-continuity` conflict rule (match a valid observed state or flag an approved repair; do not auto-adopt a clear identity drift or plot mistake) rather than writing the intended state as if it happened. If a clean handover frame is earlier than the outgoing clip's final frame, trim the outgoing clip at that handover or state the intentional overlap so there is no temporal jump.

Account for every cut, filling in by affected group:

| Group | Check |
|---|---|
| People | Characters present, eye-line targets, left/right relationships, emotional progress |
| Place | Scene geography, screen direction, light direction |
| Objects and states | Clothing, injuries, props, hand states, blood, snow, mud, sweat, water, fire, smoke, object states |
| Not allowed | Action reset, teleporting, changing landmark distances without motive, extra people or objects after a cut |

For each shot keep the first-frame occupants, who is on which side and how far from whom, eye line and body facing, landmark adjacency, and what must not have changed after the cut explicit; tying a person to a door frame, pillar, or table edge prevents the whole space from drifting with them. Detailed handover, next-pose, camera-motion, and lighting matching rules are in the `shot-continuity` skill; detailed story-state recovery is in the `narrative-continuity` skill.

Using the previous clip's tail frame as the next clip's first frame is the exception, not the default: by default bind the tail frame as an ordinary reference for scene layout, blocking, wardrobe, lighting and colour continuity, plus canonical portraits for identity. Use `first-frame` only from a composed verified opening still, or from a tail or handover frame that passes all three continuous-take conditions in [long-video-chaining](../../../long-video-chaining/SKILL.md) (same camera setup with no cut or time jump; every face identifiable anywhere in the next clip already identifiable in that frame; sharp frame with no heavy blur, smear, morphing or compression damage). Follow that skill for the per-clip face inventory, schema-gated exceptions for a new face, clean handover-frame selection, image-gen re-anchoring bridges, and `sequence` vs `first-frame` wiring.

## 10. Constants first

Anything that must be identical across two or more prompts is written as a verbatim constant at project level before work starts: appearance descriptions, spatial maps, the lighting contract, voice, commonly used lock sentences (the style section does not go into video prompts; the reference images carry it). There is only one test: it must be exactly the same in more than one shot. What you cannot answer does not go into a constant.

Write constants in one fixed place — a production notes document under `docs/` in the Library — not AGENTS.md (which holds only the style entity ID and preferences); per shot, change only action, timeline, camera position, viewing angle and the locks specific to that shot, and paste the rest verbatim. Changing wording means resampling: the same character's clothing, hair colour and accent differ subtly between two adjacent shots, and the audience cannot say what is odd, only that it "is not the same film".
