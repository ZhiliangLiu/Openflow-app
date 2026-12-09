# Source text and chapter events

This stage organises the novel or story the user provides into a traceable event table that grounds the story skeleton.

## Inputs

- The confirmed project configuration, plus constraints such as adaptation scope, fidelity to the original and what may be adjusted.
- The chapter text, story text or existing script the user provides; keep the real source and its original numbering.
- Any source index, event table and confirmation record already on the script canvas; keep using existing confirmations.

## Required reading before starting

- You must read "Order of application" and "Event judgement and the three densities" in [Screenwriting method](knowledge/scriptCraft.md) before extracting the source text; an adaptation proposal cannot replace source facts.
- When the type is confirmed, you must read "Use and placement on the canvas" in [Narrative genres](knowledge/narrativeGenres.md) and the corresponding type, and identify the everyday moments, silences, relationships, clues or actions that need to be kept; when the type is undecided, extract facts only and record candidates, and do not set the tone on your own.

## Execution method

1. Following [Canvas operations](canvasOperations.md), read the workspace and the script canvas and locate existing results.
2. Check the actually readable source text and chapter range; when chapters are missing or an attachment cannot be read, state the gap clearly and fill in the inputs this stage needs first.
3. When the source is long, work chapter by chapter and keep the source path and chapter index; do not claim to have read the complete source based on a summary.
4. For novel input, follow the original chapter order and summarise each chapter's events in exactly one row; extract the events that most affect the protagonist and the main line, and keep only the necessary causality, character relationships or foreshadowing for other events. Write additional detail for chapters with several events as a separate chapter supplement, without increasing the number of summary rows or merging different chapters.
5. For a core event, state clearly "who takes what action, producing what result" in about 30–60 characters; do not retell a whole stretch of dialogue.
6. Unify the main form of address for the same character and record aliases; do not treat an alias as a new character.
7. Mark the relationship to the main line, information density, emotion and estimated adaptable duration. Keep the old duration reference: high density with high emotion about 45–60 seconds, medium about 35–45 seconds, low density about 25–35 seconds; write the specific estimate in each row with "s" and connect emotion with "+" text labels. This value is an adaptation estimate of the chapter content; it does not mean one chapter per episode, nor is it the duration requested for the later video.
8. When the user provides only an original story idea, organise it by confirmed paragraph or plot unit; mark newly created content explicitly as a proposal and never pass it off as source fact.

## Writing to the script canvas

The default location is `画布/剧本.json` in the workspace; actual paths and node operations follow [Canvas operations](canvasOperations.md).

- Save the source, coverage, chapter titles and any gaps in the "source index" node.
- Save the event table in the "chapter event table" node; when content is long, group it by actual chapter but keep it on the same script canvas.
- Summary rows keep the following seven fields; detail about goal/obstacle, new information and who knows it, important props, relationship changes and foreshadowing goes in a separate chapter supplement that keeps the real source. Save the supplement and the corresponding chapter summary in the same node, so that later reads of chapter events read both and do not read only the seven-field table. For density or genre expression that needs strengthening, write a separate "adaptation candidates" text node; do not rewrite the fact table.
- When the source already has a readable file, register the source and how to locate it first, and avoid piling up the full text again.
- Update the existing corresponding node; do not create a duplicate script canvas or a full event table just because you entered this stage again.

The novel event summary table is fixed at seven fields, one row per chapter; a header may be added for readability on the canvas. When an original idea has no original chapters, use one row per confirmed plot unit and state clearly that these are not original chapters:

| Source chapter/paragraph | Characters involved | Core event | Relationship to the main line and why | Information density | Estimated duration (s) | Emotion |
|---|---|---|---|---|---|---|
| Real number and title | Standard form of address | Action and result | Strong/medium/weak (short reason) | High/medium/low | Specific estimate such as 50s | Text labels such as conflict+turn |

## Quality gate and confirmation

- Every row can be traced to a source that was read; no invented chapters and nothing beyond the confirmed scope.
- The confirmed scope has no omissions; the number of novel summary rows equals the number of chapters processed, and numbering corresponds item by item; you cannot split three chapters into several event rows and still claim the old summary format. Chapters that cannot be read or are not yet processed are marked clearly as incomplete; do not fabricate events to fill the row count.
- Events are faithful to the source; character names are consistent; the strength of the main line is justified; dialogue extraction lands on results.
- Check against the method you read: has "an event happened" been mistaken for a plot with causal change, and has a row with a weak main line caused you to miss emotionally important everyday moments, clues or environmental information for that type.
- After writing, read the nodes back and check that the event table and source index really exist and are complete.
- Show the user the coverage, event summary and gaps that need decisions, and wait for explicit confirmation.
- When the user asks for revisions, change only the chapters involved and recheck; do not rerun other confirmed chapters.

After confirmation, proceed to [Story skeleton](storySkeleton.md); completing event extraction is not the same as the story skeleton being approved.

## Legacy basis

`src/routes/novel/event/generateEvents.ts`, `src/utils/cleanNovel.ts`, the `eventExtraction` in `src/lib/initDB.ts`.
