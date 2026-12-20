# Interactive drama

A drama where viewers make choices during playback and immediately see different consequences: a trunk, choice nodes and several endings. Branches must bear weight; it is not cutting one line into several segments. Test: remove the "choices"; is the story still complete? If complete, interaction is decoration; if not, the branches bear weight. Decide first whether this is interactive drama (story develops naturally, weak interaction) or interactive film-game (choice-driven, strong interaction, may include puzzles); their node density and production volume differ, and changing midway means redoing.

## Applies / does not apply

- Applies: interactive drama (story develops naturally, weak interaction) and interactive film-game (choice-driven, strong interaction, can include puzzles).
- Does not apply: only one line → `references/sop/shortDrama/portraitDrama.md` / `references/sop/shortDrama/landscapeDrama.md` by scale; only bullet comments or comment-section voting with no story change → unit drama or vertical short drama, do not put an interactive shell on it; small games where operation, levels and numeric growth are the main body → beyond this skill, define the boundary first.

## Must ask before starting

1. When do viewers make choices: one key decision, or once every 1–2 minutes? — decides interactive drama vs interactive film-game, and the cost.
2. How long is the trunk and each ending? — from this calculate single-path length, total branch duration and ending count; missing one makes cost estimation impossible.
3. What is the cost of this choice: who is lost, what is lost, what is exposed? — without cost, it does not matter which one viewers choose.
4. Should branches "change the path" or "change the result"? — changing the path means redoing the entire asset set; changing the result means making only one more segment.

Conservative defaults if unanswered: trunk share ≥70%, 3 endings, and single path ≥30 minutes. State they can be overridden. If the choice between interactive drama and interactive film-game is still unclear, describe one sentence each and let the user choose.

## What makes it work

- Specs and cost: single path ≥30 minutes; total branch duration (sum of all branch segments) ≥60 minutes; trunk share ≥70%; each node 10–30 seconds; 2–3 options per choice; 3–6 endings, all answering the same question. Calculate physical total = trunk + sum of branch-exclusive segments before writing the script (for example, a 30-minute trunk + 3 endings with 10 exclusive minutes each = 60 minutes physical, 40 minutes single path, trunk share 30 ÷ 40 = 75%); if one branch gains 30 seconds, the whole work gains 30 seconds multiplied by the number of branches.
- 30-minute trunk beats: Cold open → Situation established → Trunk progression → Convergence → Ending. The cold open shows a concrete situation where "something is about to happen", letting people know whose decisions they are making; situation established says who wants what, who blocks it and what the cost is (if not answered, everything after is blind choosing); trunk progression runs events and information in parallel, with a "this is not over yet" hook periodically and a choice node every few minutes; convergence converges on the main question, leaves a line of "if you had chosen the other one" aftertaste, then enters the ending.
- Fork layer: a choice node every few minutes (interactive film-game: every 1–2 minutes) puts the cost on the table just before the node; option copy states only the action, no spoilers. Each fork segment changes only one variable—one person, object, line or corner of the space; each ending answers the same question and can be understood independently.
- Cost-saving forks: put choices in the middle (at the start viewers have no feeling for characters; at the end they cannot see consequences); fork only at the ending when possible; set node length by clarity and attention, not even distribution because each node must finish its line or action. Move forks later when branches start to feel like two stories, because shared trunk keeps them one story.
- Hard constraints: no dead ends; no fake branches (A and B must not lead to the same segment) because a choice that leads to the same refusal is a lie; each node is understood independently; endings change one thing lost and show it through images, not only one line, because a line change feels like the same ending; the cost is visible just before each choice node so the decision has stakes.
- Methods: [story and screenwriting](references/methods/storyDevelopment.md), [asset design](references/methods/assetDesign.md), [segmentation and assembly](references/methods/segmentationAndAssembly.md), [shot design](references/methods/shotDesign.md), [prompt writing](references/methods/promptWriting.md), [sound](references/methods/sound.md).

## AI-generation specifics and pitfalls

- Branch variants modify from the trunk master; unchanged items go in a preserved list. Branch shots copy the trunk shot's spatial map, lighting and references first, then change that one variable so the branch stays recognizable; the first branch shot uses the same camera position or shot size as the trunk's last shot.
- Add a "branch" column to the asset table showing which assets each branch references, so reuse is visible. Branch-exclusive characters need no sheet; branch space variants modify from the master changing only one place (door open, light off, table moved); key props carry branch variables (who holds the letter, whether the cup is broken).
- Choice interface assets—option cards, countdown, back, replay—are made in post and never generated because generated interfaces are unusable and must be swapped; the interface is not made in generation. A choice needs audible feedback (a beat of silence, a low frequency, a click); branch ending music can return to the main menu.
- Build order: trunk → the most expensive branch → the rest; verify the convergence point connects first because the trunk and costliest branch expose asset and convergence problems before cheaper branches. Fix turnarounds for trunk characters, normally with a key variant.
- Pitfalls: a choice placed at the end feels inert → move it to the middle and play a different next segment immediately; branches look obvious at a glance → copy the trunk's space, light direction and references first because a branch must stay in the same world; convergence does not connect → hard-code the same starting state before convergence so both branches land on matching character positions and held objects; option copy spoils the result → state only the action because a spoiler removes suspense.

## Assets and reference sheets

Reference sheets are needed for trunk characters (including the normal state and key variant), trunk space masters and key props; branch space variants derive from the master by changing one place. Dramatised imagery is generated from those sheets.
