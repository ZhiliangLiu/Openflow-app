# Story skeleton and episode outline

This stage determines the story line, character arc and episode plan; the legacy version groups them all under the story skeleton.

## Input

- Confirmed project configuration: total episode count, per-episode duration, source scope, aspect ratio, style and adaptation constraints.
- The confirmed original text index and chapter event table, plus any skeleton and confirmation records already in the script canvas.
- Key characters, plot points to keep, ending direction the user explicitly requested, and any applicable distribution arrangements.

## Required reading before execution

- You must read the density, story core, characters, information gap and reversal, result template and review sections of [Screenwriting method](knowledge/scriptCraft.md); read its quantitative reference as well when using a commercial short-drama rhythm.
- You must read the common rules and the confirmed main genre of [Narrative genres](knowledge/narrativeGenres.md); read auxiliary genres only when there is a real genre blend. Organize the skeleton by the corresponding beats, and do not apply single-thread, reversal counts or fast pacing to every subject.

## Execution method

1. Read back the real nodes according to [Canvas operations](canvasOperations.md); if a skeleton already exists, understand it first and then modify it locally.
2. Define the story core in one sentence: the protagonist's goal, the core obstacle, and the most compelling conflict in the story.
3. Write the protagonist's character arc from the initial state, through the key turn, to the final change; for core characters write identity, traits, circumstances, actions and ending direction.
4. Organize the three-act structure of setup, development, climax and resolution, explaining each act's function, the source it covers, the corresponding episodes and the turn at the end of each act.
5. Plan episode by episode according to the confirmed total episode count; each episode must make clear the causal continuity, conflict/relationship/emotional changes, new information and ending point. A regular episode builds expectation for the next episode; the final episode delivers the confirmed ending, and leaves a follow-up hook only when the user asks for an open ending or a next season.
6. For every keep, compress, merge or delete, explain the basis, and avoid simply distributing chapters evenly across episodes.
7. For key reversals, register the planted information and the payoff position; a reveal must have prior basis, and must not rewrite a character setting that has not been permitted.
8. When the project really has payment or distribution beat requirements, design according to the confirmed configuration; when not required, do not impose marketing beats.

## Write to the script canvas

The default location is the workspace `画布/剧本.json`; the skeleton and the outlines of all episodes are all in this main canvas.

- "故事骨架" (story skeleton) section: story core, desire and obstacle, key events of the character arc, five-element mini-biography, ability boundary/cost, way of speaking, appearance design, three-act structure.
- "分集大纲" (episode outline) node, or nodes grouped by episode: source handling, goal/obstacle/choice/result, emotional changes, new information and the knowledge gap between audience and characters, ending expectation.
- "改编决策记录" (adaptation decision record) section: global cut basis, foreshadowing sources and planting/payoff positions, applicable distribution beats.
- "叙事方法决策" (narrative method decision) section: main/auxiliary genres, selected paragraph beats, relationship or power changes, concrete performance actions, sound intent and the abandoned templates with reasons; do not write only genre tags.
- Update the corresponding existing nodes, and preserve real node locations according to [Canvas operations](canvasOperations.md).

The per-episode outline contains at minimum:

| Episode | Episode title | Source scope | Dramatic function | Scene core | Source handling and reason | Ending point and expectation/resolution |
|---|---|---|---|---|---|---|
| A single integer | Title of this episode | Real chapters/paragraphs | Role of this episode | Main conflict and change | Keep/compress/merge/delete | Next-step expectation or final-episode payoff |

When there are many episodes, write the overview first, then expand the first episode, the act-turn episodes, the climax episode and user-specified episodes; the overview must still have one row per episode, and must not use a range row to stand in for multiple episodes.

## Quality gate and confirmation

- The number of episodes exactly equals the configuration, with no skipped or repeated numbers; when one chapter is split into multiple episodes, note the fragments used by each episode.
- Every source has a clear destination, including deleted content; there are no nonexistent chapters or new plot points without permission.
- Character motivations and changes hold up; the three acts are causally coherent; each episode has substantive progress and an ending point suitable for this project.
- The estimated length suits the target duration; the cut records are consistent with the episode content; reversals can be traced back to planted basis.
- Locate problems according to the review dimensions of the screenwriting method: whether desire and obstacle hold up, whether character choices bring consequences, whether each episode adds information/emotion/relationship, whether the genre beats actually land on episodes and scenes.
- After writing, read back the results, independently check the above problems, and show the user a summary of the plan, the specific problems and suggestions.
- Wait for the user to explicitly approve, request changes, or redo; scores and internal self-checks passing cannot replace user confirmation.
- Local revisions update only the affected episodes, characters or decisions, while checking continuity with the previous and next episodes and the mainline.

After confirmation, proceed to [Adaptation strategy](adaptationStrategy.md).

## Legacy basis

`data/skills/script_execution_skeleton.md`, `data/skills/script_agent_supervision.md`, `data/skills/script_agent_decision.md`.
