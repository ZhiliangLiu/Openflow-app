# Single-episode director's plan

Handle only the one episode that is currently confirmed. For the complete order see [SKILL.md](../SKILL.md); for stage authorization see [stage review](stageReview.md); for canvas operations see [canvasOperations.md](canvasOperations.md).

Before starting, read "Scene breakdown and performance evidence" in [Shot craft](knowledge/shotCraft.md) and the confirmed type in [Narrative genres](knowledge/narrativeGenres.md), re-read the narrative-method decisions on the script canvas and this episode's creative decisions, and use those methods to complete the scene breakdown, emotion and performance planning below. For visual style, reuse only the [style entries](knowledge/visualStyles.md) confirmed in the asset stage; do not choose the type or art style again in the director stage, or split shots ahead of time. When a final draft exists but no method record does, analyse only the clues, relationships and emotions already present in the source text; do not invent creative intent or plot.

## Inputs and destinations

- The official script comes from the confirmed node for this episode in `画布/剧本.json` (the workspace canvas folder's `剧本.json`); record its actual node identifier and version.
- Read the assets available for this episode and their confirmed status from `画布/资产.json`; check only real names and references and do not create assets here.
- Write the director's plan, review comments and confirmation record into the episode canvas, for example `画布/分集/第001集.json`.
- If a plan already exists, read it before changing it; keep content this revision does not affect, and never overwrite the canvas with a chat summary.

## Method

1. Split scenes along the script's existing scene headings; without scene headings, use a change of location, a time jump or the end of a continuous scene as the boundary.
2. Number scenes `Sc1, Sc2...` in narrative order, covering every scene, and do not add plot inside a scene.
3. For each scene, count dialogue lines and characters, including dialogue, monologue, OS, VO and any text information that must be conveyed; record zero when there is no dialogue.
4. For each scene, record emotional intensity from 0 to 10 and a one-sentence emotional tone; where there is progression, state the starting point and the end point.
5. Turn key emotional moments into eye line, breathing, posture and movement amplitude that the script supports; write consistency anchors, spatial distance, concrete environmental sound sources and error-prone points as notes downstream stages can act on, and do not use an emotion word list to add thrown objects, crying or new dialogue.
6. Propose a transition between scenes only when a jump in time or space, or a drop in emotion, needs bridging; scenes that can cut together directly need no forced transition.
7. Any newly added connective action or insert shot must be explicitly marked "proposed added transition" (拟增补过渡), state which two scenes it connects, and wait for the user's confirmation.

The director's plan covers scene breakdown, dialogue counts, emotion and cautions; it does not write the storyboard table ahead of time or start media generation.
Lighting and visual style reuse the confirmed assets; this stage invents no conflicting light and shadow and arranges no music that was not requested.
The dialogue text still follows the official script; the counts cannot justify deleting or changing dialogue or compressing the plot.

## Results written to the canvas

Create or update a readable director's plan on this episode's canvas, containing at least the following three parts:

| Scene | Scene name | Dialogue lines | Dialogue characters | Emotional intensity | Emotional tone |
|---|---|---|---|---|---|
| Sc1 | Location in the script and the current scene | Actual count | Actual count | 0–10 | start → end |

- Per-scene cautions: scene number, emotional moment and its visible performance evidence, consistency anchors, spatial distance, environmental sound sources, error-prone notes; describe how the type's method is carried out according to this episode's actual content, for example which existing clue the audience can know at this point, what kind of pause a comic reaction needs, which everyday action expresses a family relationship; omit items that do not apply.
- Scene transition table: preceding and following scenes, transition method, specific connective content, whether it is a proposed addition; write "none" (无) when no transition is needed.
- Source record: the official script node and version, real references to the assets involved, the scope of this revision.

## Read-back and confirmation

1. After writing, read this episode's canvas back and check that no scene is missing or duplicated, numbering is continuous, and every scene's emotion and cautions are complete.
2. Check the sources of the dialogue counts, the performance evidence and the proposed additions, and make sure emotion word list examples or creative suggestions have not been mixed in as confirmed plot.
3. Show the user the canvas location, the scene breakdown summary and the transitions that need a decision, and state clearly that it is currently "pending confirmation" (待确认).
4. Wait for the user to confirm or request revisions; when the user confirms only part, mark only that part as approved.
5. Once the confirmation record is written to this episode's canvas, stop; the main flow decides the next stage, and do not automatically analyse or generate derived assets.

For source and old-protocol differences see the director's plan mapping in [sourceMap.md](sourceMap.md).
