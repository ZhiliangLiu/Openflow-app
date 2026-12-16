# Interactive drama

A drama where viewers make choices during playback and immediately see different consequences: trunk + choice nodes + several endings. Branches must bear weight; it is not cutting one line into several segments.

## 1. Applicable / not applicable

- Applicable: interactive drama (story develops naturally, weak interaction) and interactive film-game (choice-driven, strong interaction, can include puzzles).
- Not applicable: only one line → follow `portraitDrama.md` / `landscapeDrama.md` by scale; only bullet comments, comment-section voting, with no story change → unit drama or vertical short drama, do not put an interactive shell on it; small games where operation, levels, and numeric growth are the main body → beyond this skill, define the boundary first.
- **One-sentence criterion: remove the "choices"; is the story still complete?** If complete, interaction is decoration; if not, the branches bear weight.

**Decide one thing first**: interactive drama or interactive film-game. Their node density and production volume differ; changing midway means redoing.

## 2. Questions to ask before starting

One at a time; skip what is already known.

1. When do viewers make choices: **one** key decision, or once every 1–2 minutes? — decides interactive drama vs interactive film-game, and the cost.
2. How long is the trunk and each ending? — from this calculate single-path length, total branch duration, and ending count; missing one makes cost estimation impossible.
3. What is the **cost** of this choice: who is lost, what is lost, what is exposed? — without cost, it does not matter which one viewers choose.
4. Should branches "change the path" or "change the result"? — changing the path means redoing the entire set of assets; changing the result means making only one more segment.

If after two asks it is still "whatever": describe one sentence each for interactive drama and interactive film-game and let them choose; for the rest apply conservative values: trunk share ≥ 70%, 3 endings, single path ≥ 30 minutes, and state that it can be overridden.

## 3. Specifications

| Item | Starting value | Notes |
|---|---|---|
| Single path duration | ≥ 30 minutes | Duration to complete one ending |
| Total branch duration | Sum of all branch segments ≥ 60 minutes | A different number from single path; do not confuse the two |
| Trunk share | ≥ 70% | Shared segments ÷ single path duration; the later the fork, the higher this number |
| Node duration | 10–30 seconds | Explains one action or one key line |
| Choices per node | 2–3 options | More than 3 and viewers start clicking blindly |
| Ending count | 3–6 | All endings answer the same question |

**Calculate cost before writing the script**: physical total = trunk + sum of branch-exclusive segments. Example: 30-minute trunk + 3 endings with 10 minutes of exclusive footage each = 60 minutes physical total; single path 40 minutes; trunk share 30 ÷ 40 = 75%. If one branch gains 30 seconds, the whole work gains 30 seconds multiplied by the number of branches.

## 4. Structure

30-minute trunk:

| Segment | Timeline | Share of trunk | What this segment must accomplish |
|---|---|---|---|
| Cold open | 0:00–1:00 | 0–3.3% | A concrete situation where "something is about to happen", letting people know whose decisions they are making |
| Situation established | 1:00–3:00 | 3.3–10% | Who wants what, who blocks it, what the cost is; if this is not answered, everything after is blind choosing |
| Trunk progression | 3:00–26:00 | 10–86.7% | Events and information run in parallel; a "this is not over yet" hook every 60–90 seconds; a choice node every 3–5 minutes |
| Convergence | 26:00–30:00 | 86.7–100% | Converge on the main question; leave one line of "if you had chosen the other one" aftertaste, then enter the ending |

Fork layer (not counted in trunk share):

| Segment | Duration | What this segment must accomplish |
|---|---|---|
| Choice node | Every 3–5 minutes (interactive film-game: 1–2 minutes) | Put the cost on the table 3 seconds before the node; option copy states only the action, no spoilers |
| Fork segment | 30 seconds–3 minutes per fork point | Each branch changes only one variable: one person, one object, one line, one corner of the space |
| Ending | 30–60 seconds each | Answer the same question; each ending can be understood independently |

Cost-saving fork strategy: put choices in the middle (at the beginning viewers have no feeling for the characters; at the end they cannot see the consequences); fork only at the ending; set node length by "can explain it clearly and hold attention", not by even distribution.

Three hard constraints: no dead ends; no fake branches (A and B must not lead to the same segment); each node can be understood independently.

## 5. Asset list

| Type | Quantity | Make a sheet? | Notes |
|---|---|---|---|
| Trunk characters | 2–4 | Yes | Includes "normal state + key variant" |
| Branch-exclusive characters | 0–1 per branch | No | Appear only in that branch; no sheet |
| Trunk spaces | 1–3 | Yes (masters) | Branches share the master, changing only corners and furnishing states |
| Branch space variants | Per branch count | Modify from the master | Change only one place (door open, light off, table moved) |
| Key props | 2–3 | Yes | Branch variables usually land on props: who holds the letter, whether the cup is broken |
| Choice interface assets | 1 set | No | Option cards, countdown, back, replay; made in post, not generated |

Add a "branch" column to the asset table: which assets are referenced by which branches, so reuse rate is visible at a glance.

## 6. Methodology references

Files below are in `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | [Story and dramaturgy](../../methods/storyDevelopment.md) 1, 4–7, 9, 11; [Format rules/script](../../methods/formatRules/script.md) | Draw the node tree before writing the script; write branch segments as "independent scenes": enter with a cost, leave with a consequence; write option copy in a separate draft |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 1–7; [Format rules/assets](../../methods/formatRules/assets.md) 6 | Branch variants are modified from the master; unchanged items go in the preserved list |
| S4 | [Segmentation and assembly](../../methods/segmentationAndAssembly.md) 8–10; [Shot design](../../methods/shotDesign.md) 5, 6; [Prompt writing](../../methods/promptWriting.md) 2 | Branch shots copy the trunk shot's spatial map, lighting, and references first, then change that one variable; the first branch shot uses the same camera position or shot size as the trunk's last shot |
| S5 | [Segmentation and assembly](../../methods/segmentationAndAssembly.md) 9; [Generation and rework](../../methods/generationAndRevision.md) | Order: trunk → the most expensive branch → the rest; verify the convergence point connects first |
| S6 | [Sound](../../methods/sound.md) | A choice needs audible feedback (a beat of silence, a low frequency, a click); branch ending music can return to the main menu |

This category does not use: script and narration. The interface is not made in generation; composite everything in post.

## 7. Production workflow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Decide interactive drama vs film-game, single path, total branch duration, ending count; calculate production volume | Specs + cost estimate |
| S1 | Node tree: trunk nodes, choice points, branches, convergence points, endings, numbered; then write the script | Node tree + branch structure table + script |
| S2 | Build a reuse table by branch; calculate which branch is the most expensive first | Asset table (with branch references) |
| S3 | Make trunk characters and trunk spaces first | Adopted assets |
| S4 | Write trunk shots fully; branch shots only "what changes + what is preserved" | Prompts numbered by branch (S01-A...) |
| S5 | Trunk → most expensive branch → the rest | Adopted segments + splice table |
| S6 | Choice feedback sounds, branch effects, subtitles | Mixed master + branch sound table |
| S7 | Accept node by node per section 8 | Final cut + branch structure table |

## 8. Acceptance checklist

- [ ] Remove the "choices" and the story no longer holds
- [ ] Single path ≥ 30 minutes, trunk share ≥ 70%; total branch duration ≥ 60 minutes
- [ ] 3–6 endings answering the same question; each node 10–30 seconds
- [ ] The cost is visible in the 3 seconds before each choice node; 2–3 options with no spoilers
- [ ] No dead ends, no fake branches
- [ ] Branch and trunk segments share the same face, same clothing, same room, same light direction
- [ ] Each node can be understood independently

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| Viewers feel nothing after choosing | Choice placed at the end; consequences invisible | Move it to the middle; play a different next segment immediately after the choice |
| Branches increasingly look like two stories | Fork too early, too few shared segments | Move the fork later |
| Choosing A or B shows the same segment | Fake branch | Change at least one visible thing |
| Added branches are obvious at a glance | Light direction and space not copied from the trunk | Copy the trunk shot's space and light first, then change the variable |
| Cost out of control | Calculated total duration only, not branch-exclusive segments | Estimate "trunk + branch count × exclusive segments"; build the cheapest structure first |
| The three endings only change one line | Endings do not change the cost | Each ending changes one "thing lost", shown through images |
| Nodes too short to understand | Cut nodes by average duration | Give each node 10–30 seconds; first ensure one line or one action is complete |
| Convergence does not connect | At the end of two branches, character positions and held objects differ | Hard-code the same starting state before convergence; both branches land on it |
| Option copy spoils the result | Written as "the truth comes out after calling the police" | Options state only the action: "call 110" / "check the surveillance first" |

## 10. Example

The example only demonstrates usage; it is not a template, and project content is written according to reality.

- Requirement: "Want to make an interactive drama where viewers help the heroine decide whether to call the police."
- Values: interactive drama (weak interaction); 30-minute trunk, 3 endings with 10 minutes of exclusive footage each → 60 minutes physical total, single path 40 minutes, trunk share 30 ÷ 40 = 75%.
- One sentence: all three endings answer the same question — "does she still live here in the end?"

Node tree (excerpt):

```text
S01 Main trunk 0:00–4:00  She comes home from work to the shared flat, finds the door lock forced, and her drawer searched
N1  Choice node 4:00 (20 seconds)  The cost comes first: calling the police means handing over evidence that the landlord rents illegally, and she may be evicted too
    A "Call 110"        → S02-A exclusive segment, 2 minutes: the police arrive, and the landlord turns hostile on the spot
    B "Check the surveillance first"  → S02-B exclusive segment, 2 minutes: she sees her roommate's boyfriend in the corridor surveillance footage
    A and B both land on the same starting state: she sits on the corridor steps, the phone screen lit, and the roommate comes up from downstairs → converge at M1
M1  Main trunk 4:20–8:30 ……
N2  Choice node 8:30 …… (then one node every 3–5 minutes)
E1 / E2 / E3  Three endings of 10 minutes each, all answering "does she still live here in the end"
```

The easiest mistake: at the end of the two branches she is at home in one and at the police station in the other, so the convergence does not connect. Define the starting state for convergence before forking.
