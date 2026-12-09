# Adaptation strategy

This stage turns the confirmed story skeleton into trade-offs and expression principles that the screenwriter can follow directly.

## Inputs

- The confirmed project configuration, chapter events, story skeleton, and complete per-episode outline.
- The user's requirements for fidelity to the source, changeable scope, style, characters, ending, and target audience.
- Existing adaptation strategy and confirmation records; keep decisions that remain valid.

## Required reading before execution

- You must read "Adaptation trade-offs and world setting", "Information gaps, hooks, and reversals", and "Review methods and issue grading" in the [screenwriting methods](knowledge/scriptCraft.md); review the character and density methods when needed.
- You must read the general rules in [narrative genres](knowledge/narrativeGenres.md) and the confirmed primary/secondary genres, and use their methods for information release, performance, sound, and negative space to design specific medium conversions; do not merely compress dialogue.

## Execution method

1. Read back the skeleton, events, and existing strategy per [canvas operations](canvasOperations.md), and first check whether prerequisite confirmations are complete.
2. Distill 3–5 core adaptation principles; for each, write its priority, positive guidance, and boundaries that must not be crossed.
3. Principles must serve the story core, character motivation, and confirmed character arcs; do not replace specific practices with generic "tighten the pacing".
4. Convert source narration, psychological description, and background information into visible action, situation, necessary dialogue, or concise OS/VO.
5. List content to delete, compress, or merge, with reasons and impact on the main line, and align each item with the skeleton decisions.
6. Design the gradual presentation of the world setting: when each key setting appears, who introduces it, and how much the audience needs to know at that moment.
7. Keep character language, behavior, and appearance recognition consistent, and consider aspect ratio, duration, and what AI generation can realistically achieve.
8. When the user asks for fidelity to the source, perform only permitted medium conversion; when new settings, merged characters, or ending changes are involved, list them separately as items pending confirmation.

## Writing into the script canvas

The default location is the workspace's `画布/剧本.json`; the strategy and all scripts share this canvas.

- Update the "Adaptation strategy" node with core principles, cut decisions, world-setting presentation, and visual expression constraints.
- Write trade-offs per the knowledge templates: source chapter/scene, one of the three densities or genre functions, replacement method, and affected characters/setups; for the world setting, write first appearance, action evidence, degree of explanation, anchor character, audience viewpoint, and later reinforcement.
- Update the "Narrative method decisions" node with the specific emotional beats, information gaps, key actions/subtext, negative space, and sound intent adopted; for complex interactions, keep the plot goal and confirm the generation plan separately according to current capabilities.
- When a change affects the confirmed skeleton, mark the specific conflict first and explain which nodes need adjustment; do not quietly overwrite the skeleton.
- Mark new decisions pending confirmation separately from confirmed principles so later screenwriting does not misuse them.
- Read, write, and locate nodes per [canvas operations](canvasOperations.md).

Core principle template:

| Priority | Principle | Specific execution | Negative boundary |
|---|---|---|---|
| High/Medium/Low | Adaptation problem being solved | Corresponding character, scene, or expression method | Content that must not be deleted or changed |

Trade-off template: `source → keep/compress/merge/delete → reason → impact on the main line and character arcs → corresponding episode number`.

## Quality gates and confirmation

- Each principle has a specific execution method and boundaries, and does not violate user requirements.
- Content marked for retention in the skeleton has not been deleted by the strategy without authorization; new trade-offs explicitly list conflicts and impact scope.
- The world-setting explanation can emerge naturally from the plot; no necessary setting depends on a long exposition block to be understood.
- Character behavior, emotional tone, setups, and reversals are consistent with the skeleton; causality is not broken just for excitement.
- Check cuts against the methods and taboos of the genres you read: whether necessary setup, everyday repetition, silence, key reactions, or human cost were mistakenly removed; every replacement must still fulfill the original scene's function.
- Visual and dialogue arrangements fit the confirmed aspect ratio and per-episode duration; do not assume that only vertical or a fixed short-drama form is allowed.
- After writing, read back the strategy, check its specific correspondence with the skeleton, then show the summary and pending decisions.
- Wait for explicit user confirmation before writing the script; when revisions are requested, handle only the specified principles and their affected content.

After confirmation, proceed to [episode scripts](episodeScript.md).

## Legacy basis

`data/skills/script_execution_adaptation.md`, `data/skills/script_agent_supervision.md`, `data/skills/script_agent_decision.md`.
