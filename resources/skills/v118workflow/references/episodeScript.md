# Per-episode script

This stage writes a producible script episode by episode; the official scripts of all episodes are kept together in the main script canvas.

## Inputs

- The confirmed project configuration, story skeleton, episode outline and adaptation strategy.
- The source text and events corresponding to the current episode, plus the previous episode's confirmed script and the characters' state at its end.
- The episode number explicitly to be handled this time; any existing script for this episode, the user's revision notes and confirmation records.

## Required reading before starting

- You must read "Single-episode emotion, action and dialogue", "Result templates you can fill in directly" and "Review method and problem grading" in [Screenwriting method](knowledge/scriptCraft.md), and re-read the information-gap/reversal decisions already adopted for this episode.
- You must read the general rules in [Narrative genres](knowledge/narrativeGenres.md) and the primary/secondary type used by this episode. Turn its beats, performance, information release, sound and taboos into actual scenes; do not merely write "uses the style of a certain type".

## Execution method

1. Following [Canvas operations](canvasOperations.md), read back the inputs and current progress and locate the specified episode that still needs writing or revision.
2. Focus on one episode at a time: extract its source, dramatic function, scene core, cut decisions and ending point; the final episode closes on the confirmed ending and does not force a hook for a next episode.
3. Connect to the previous episode's time, place, character relationships, appearance and key prop states; do not regenerate every completed script.
4. Organise concrete scenes so that action, dialogue and scene changes drive the plot; turn psychological description into performable behaviour or necessary OS/VO.
5. State the scene number, location, time/interior-exterior, characters in the scene, action and expression, dialogue, necessary sound and transitions.
6. Estimate duration from the configuration; roughly 150 characters per minute is only a reference for dialogue, while action and pauses count separately, and never treat a character-count conversion as a measurement.
7. Check this episode's new information, changes in conflict and end-of-episode expectation; leave shot-level technical design to the later director and storyboard stages.
8. When revising this episode, update only the specified content and recheck continuity with the previous episode and the next episode's outline.
9. For action scenes, state the goal/obstacle/choice/result clearly; for everyday, transitional and silent scenes, record the actual function of the relationship, time, information or emotion, and do not force obstacles and choices. Choose the channel for emotional expression and write performable action, check the literal words of dialogue against the real intent, who knows what, and when information is released, and keep silences and everyday moments that serve the genre.

## Writing to the script canvas

The default location is `画布/剧本.json` in the workspace; one clearly locatable official script node per episode.

- A node title such as "第001集剧本｜集标题" (EP001 script | episode title) is recommended, and the body heading keeps the work title, episode number and episode title.
- If a node for the same episode already exists, revise it in place; never create a "revised version" or "final version" as a duplicate new episode.
- A confirmed script node is the production source for that episode; the later `画布/分集/第001集.json` records its real source location.
- This stage does not move the official script to a per-episode canvas, nor create a new asset library for each episode.
- Save this episode's type beats, per-scene emotional/information changes, foreshadowing payoffs, relationship distance/power changes, key sounds and the basis for the time estimate in the "第001集创作决策" (EP001 creative decisions) text node on the same canvas; refer to existing decisions, and do not wedge analysis and model parameters into the script body.
- The official script pays those decisions off as action, dialogue, silence, necessary sound and transitions; the later single-episode director's plan reads the creative decisions before designing shots and must not re-edit the plot from the genre label alone.

The script body contains at minimum:

```text
作品名 EP001：集标题
目标时长 / 画幅 / 风格
剧情梗概：本集主要冲突、关键转折和情感变化
1-1 场景名 日/内
人物：本场实际出场人物
△具体环境、动作、表情及必要道具
人物名：台词
OS/VO：必要的内心独白或画外音
转场与下一场；本集结束点
```

## Quality gate and confirmation

- The current episode matches the confirmed outline and strategy; no other episode was added, dropped or rewritten without authorization.
- Scene numbers, characters, time and place are clear; action is performable; dialogue keeps each character's voice; there are no unsupported plot jumps.
- The estimated duration meets the target; characters, props and the state across consecutive episodes are continuous; necessary transitions and sound are not missing.
- Check the body against concrete checkpoints from the type you read: for example, whether a comedy has setup/punchline/reaction, whether a mystery clue can be traced back, whether warmth is delivered through action rather than stated; do not run only a generic format check.
- After writing, read the complete body back and check that content is not truncated and the node is correctly placed, then show the episode summary and any problems.
- Wait for the user's explicit confirmation after each episode is done before moving to the next episode or a downstream stage; when a clear batch authorization exists, act within its scope.
- Do not treat a completion notice, user silence or a passing internal self-check as confirmation.

A confirmed script can proceed to [Base asset list](baseAssets.md); the remaining episodes continue this flow within the authorized scope.

## Legacy basis

`data/skills/script_execution_script.md`, `data/skills/script_agent_decision.md`, `src/agents/scriptAgent/index.ts`.
