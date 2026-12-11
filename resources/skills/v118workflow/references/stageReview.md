# Stage review

## How to confirm each step

- First write this stage's complete, reviewable result into the canvas, and read it back through tools to confirm it was saved; long text may be split into nodes by chapter, episode, or scene, but formal content must not be truncated. Use `setCanvasViewport` and `getCanvas` to show and verify this result.
- In the current canvas's "Stage record" text node, write the stage/episode number, input version, output node IDs, check results, status, and pending decisions. Status distinguishes `draft`, `pending confirmation`, `confirmed`, `generating`, `failed`, `pending review`, and `skipped`.
- Show the canvas name and relative path, output summary, specific issues, and next-step content. Use the available `askUser` to let the user choose "confirm and move to the next step / modify specified items / redo the current step"; when there is no question tool, ask in the conversation and wait. End this stage before the user replies; do not create next-stage production nodes or trigger media generation early.
- After the user answers, record their decision. Modify only the items the user specified, read back the revised result, and confirm again; do not treat a passed check, a cancelled question, a skipped Q&A, a timeout, or silence as approval. "Continue" advances only the next stage currently awaiting confirmation.
- Configuration, assets, or specific generation batches the user has explicitly confirmed remain valid; do not ask for the same authorization again. If the user explicitly authorizes batching the same stage across multiple episodes, execute within that scope and present the results together; without such authorization, still confirm episode by episode, and do not treat the whole-project goal as approval for the entire flow.
- Read [generation authorization](../../workflow/references/methods/canvasAndDelivery.md#3-keep-confirmation-authorization-and-adoption-separate) before generating and [status check timing](../../workflow/references/methods/canvasAndDelivery.md#7-checking-generation-status) after submission. Include the actual mode, duration, aspect ratio, and resolution in the generation plan. Keep this workflow's episode-level records and approval gates.

## Continuations, revisions, and failures

For every continuation, rely on canvas content and the user's confirmation records, not chat memory alone. When existing results lack confirmation, show the existing results and obtain confirmation first; do not regenerate.

After changing upstream content, mark the actually affected downstream work: script changes call for checking this episode's director plan/storyboard/video, and asset version changes call for checking storyboards/videos that reference that asset. Mark them as pending review, keep the original output and selection records, and do not automatically redo the whole series. Confirmations that are unaffected remain valid.

When sources are missing, directories are not placed, tools are missing, or writes fail, state the specific unfinished items and recovery steps. Do not package chat text, empty nodes, fake file paths, old outputs, or started tasks as a completed stage. Handle only the scope the user requested this time; when only consulting or editing the skill, do not create a production project.
