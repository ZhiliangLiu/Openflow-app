# Canvas and delivery

A few things that easily go wrong when S5–S7 run on the Openflow canvas: how to read semantic files and the current canvas, how to handle truncation, how confirmation, authorization and adoption are kept apart, how a prompt is treated as a versioned file, and how the ledger and delivery are recorded.

Follow the project's `AGENTS.md` for naming and preferences. Read section 3 before generating, section 6 when saving finalized work, and section 7 when a submitted job is still running.

## 1. How to read the canvas and where things live

Scope rules (read [protocol/mentions](../../../protocol/mentions/SKILL.md) for the full contract):

- **Global scope = the Library.** `entities/**/*.xml` holds characters, locations, props, styles, voices, and other entities, with variants and media. `docs/**/*.md` holds scripts, storyboards, lore, and notes. Both are visible from every canvas.
- **One canvas per production unit.** An episode, sequence, or standalone video is one production unit and gets one canvas: `canvases/<canvas>/canvas.json` (layout and free-form nodes), `canvases/<canvas>/nodes/<id>.xml` (one generation card per node), and `canvases/<canvas>/results/` (adopted outputs managed by the app).
- **Scratch is not yours.** `.openflow/scratch/<session>/` belongs to temporary generation in an entity Inspector. Agents must not write there; it is never in Git, the Library, a canvas, or search.
- **References look upward only.** Canvas nodes may reference Global Library objects and nodes from the same canvas, never nodes from another canvas. To share a result with another canvas, promote it into an entity variant (Save to entity / Save as new variant), then reference the entity; never copy node IDs across canvases.
- **No `ref` or `group` cards.** Global characters, scenes, and styles are not placed on a canvas as cards. When a generation node references them, they appear automatically in the derived reference rail. Canvas `nodes` holds only `media`, `note`, and `previz`; a generation node file `canvases/<canvas>/nodes/<id>.xml` is its own card. Document references belong in text generation nodes only; image, video, and audio generation prompts never reference documents or document sections.

Read in this order and stop when you have enough:

1. Call `getCanvas` once for the current canvas overview (identity, path, revision, nodes with ID, type, and position). Pass `canvasId` when working with a specific production unit.
2. Use `semantic_query` to locate targets: `search` by name, alias, pinyin, or ID; `target` to resolve an `@{}` address; `category` to filter; `diagnosticsPath` for a file's diagnostics. Pass `canvas` to restrict generation-node results to that canvas while Global entities and documents remain visible. Use each item's `address` in `@{...}` inside its scope, and `qualifiedAddress` to tell same-named nodes in different canvases apart.
3. Read the source file with `read` when you need the full text or revision; `edit` accepts a revision returned by `semantic_query`, `read`, or `write`. Use `grep` for literal text search (not a regular expression), and `ls`/`find` for paths.
4. For canvas structure, use the canvas tools rather than hand-editing JSON: `addCanvasNode`/`updateCanvasNode` accept only `media`, `note`, and `previz` (`data.text` for notes); `moveCanvasNodes`, `deleteCanvasNodes`, and `setCanvasViewport` handle layout and viewport. Writing a generation node XML file creates its card automatically.

- Read file paths and revisions from tool results instead of reconstructing them; if you write a file, read it back to verify content.
- Manage one batch at a time; keep only the current batch, a summary, and the pagination cursor in context.
- Before writing, check whether the target file is in the current canvas scope; a reference to a node in another canvas fails with `project_model.ref.scope_violation`. If a local node has the same ID as a global entity or document, the local node shadows it and the reference warns with `project_model.ref.shadowed`; rename it instead of leaving the ambiguity.

Tool names and caps change with the host version; what carries over is this order and these boundaries.

## 2. Truncation is not evidence

Truncation is a normal return, not a failure; but truncated content cannot count as complete evidence, and a truncated receipt does not mean only half the work was done.

- `semantic_query` pages with `limit` (maximum 50) and `nextCursor`. Keep `search`, `category`, `target`, `diagnosticsPath`, and `canvas` unchanged between pages; if the cursor expires (stale cursor error), query again from the first page.
- `read` returns a text slice plus line range; continue with `offset` (use the returned `nextOffset`) and `limit`. A line exceeding the read budget is reported instead of silently split.
- `find` returns at most 500 matching paths; `grep` returns at most 200 literal matches. Narrow the path or pattern when a cap is hit.
- A truncated field or list is not proof that the rest matches. Re-read the file or query the specific target before relying on omitted content.
- Deduplicate bulk operations first. The receipt of a write may be shorter than the list; **do not repeat a write to get a complete receipt** (it would run twice); verify with `read`, `semantic_query`, or `getCanvas` instead.

## 3. Keep confirmation, authorization and adoption separate

Three kinds of decision, and neither of any two may stand in for the third:

**Content confirmation**: show a substantive stage result (script, asset plan, storyboard) and ask whether it needs adjustment. Content the user has explicitly approved, and a continuous production scope, carry straight over; do not turn every tool call into a question.

**Generation authorization**: before generating, prepare a reviewable plan with all six items — **object and count, model, complete prompt, actual references, specifications, number of runs**. Say three things to the user in plain language: what will be generated, how many images or clips, and what it is meant to confirm, plus one sentence that it "will consume compute" (state the cost estimate when you can find one, otherwise say "compute cost unknown"); put the remaining items in the ledger and give them when asked, without reciting model names and parameters word for word. Do not ask again node by node for the same plan or the same batch; added quantity, a changed plan or an extra retry all require rechecking authorization. An ordinary "continue", silence or a form failure is not new authorization.

Propose a single test image or clip before a batch, starting with the most important asset (usually the main character) or only the boards the sample clip actually uses. Once the test passes, ask about batching. This applies even to style confirmation images, samples, and failed reruns.

**Result adoption**: record "adoption decision + problem feedback + end state". A successful tool return does not mean acceptance passed: reading an image must verify identity, count, required views, clothing and objects, and readable text. A file path, a player, the existence of a file or one still frame proves nothing about having watched the whole film or heard the audio track; state honestly what you cannot check and ask the user to preview and give feedback.

**Read the scene once more before executing**: after the user replies with authorization and before actually executing, call `getCanvas` and read the configuration again and compare the six authorized items. Execute if they still match; if not, show the differences again and reconfirm. Do not use "already confirmed" to execute a configuration that was later changed in the UI.

**Bind confirmation to a snapshot, not to mutable body text**: when submitting for review, save an independent snapshot of that version and show that version; if the body changes while waiting, the original confirmation still applies only to the submitted version, and list the differences. If the original has no snapshot, mark "version basis to be verified" and do not pass the current file off as the old version.

Retrying after a failed generation without checking the cause is the most expensive mistake — it consumes compute twice. First decide which layer is wrong (identity, optics, light, action, space, performance, sound), then decide whether to change words, references or parameters.

## 4. A prompt is a versioned file

One prompt is one file, not an improvisation. The working draft has four sections, and only the last goes into generation:

| Section | What goes in it |
|---|---|
| Metadata | What this shot needs, model and reference mode, platform-level items (duration, aspect ratio, reference mode — not in the body), version number |
| Failure log | One line per item: "v2 issue 1: symptom. Fix: exactly what changed." |
| Patch log | Each entry starts with the block name: "Active references: changed to control only the face + full appearance"; end with "all other blocks unchanged word for word" |
| Final | Only the passage that can be pasted directly |

- **Change one line at a time**: the next version is word-for-word identical to the previous one except the named block; afterwards you can answer "what it was before and what it is after".
- Comments and failure logs never mix into the final section — the model treats editing notes as picture description.
- A full rewrite is another kind of failure: it throws away the parts that were already working.

**A one-line-per-shot version log**: version number, what changed, verdict (pass / fail, without commentary). Adding one line of change to the previous final version can restore any "pass" version. Storing only the latest version means no way back; a log kept only in chat breaks when someone else takes over. Mark in the log whether this round was a "reroll with the same words" or a "rewrite", and count the two separately.

## 5. Ledger and delivery

For production across turns, use a concise production notes document under `docs/` (a global Library object, for example `docs/status.md` with `kind: notes` and its front matter; create or update it with `write`/`edit`) plus the canvas overview from `getCanvas` to record facts and indexes; the substantive content stays in its own entities, documents, and node files and is not copied into the ledger. Prefer an existing project ledger. Add records only when real results exist; do not pre-build empty tables.

| Table | Fields | When to record |
|---|---|---|
| Deliverable | Identifier, use/scene, version, production canvas and node ID, body or media path, adopted fixed version, input dependencies, state and basis for confirmation | After any deliverable is produced |
| Generation attempt | Attempt identifier, asset/segment and node, prompt snapshot, model and full parameters, reference files with order and purpose, authorized scope and remaining runs, return value and actual file | Before and after every generation |
| Segment adoption | Segment and plot range, generation attempt used, adoption decision and intended interval, actual end state, checked/unchecked items, downstream dependencies | Every time adoption is decided |
| Delivery | Actually delivered files and index, scope generated/adopted/composited/collected, missing items and inputs needed to continue | When reporting completion or delivering |

A path you claim exists must come from a real read, write or node return. A local attempt identifier is only a record and must not be treated as a task ID the host never returned.

**At delivery, distinguish four states**: segments generated, segments the user adopted, the composited film, and collected copies. Without a compositing or export tool, deliver the existing results and gaps honestly and do not say "the film is finished". A generation status showing "in progress" means only that it has started; you cannot claim completion. If it cannot finish within this turn, close out the turn with a clear statement of the current state and the point of continuation.

Deliver multiple versions (main cut, clips, vertical, silent) one by one, each accepted, completed and recorded separately.

## 6. Saving finalized work

- Save the finalized art style as a style entity in the Library under `entities/` (see [global style](../globalStyle.md) section 10), not as a style card or note on a canvas.
- Save scripts, storyboards, lore, and notes as Markdown documents under `docs/**/*.md` with required front matter; save characters, locations, props, styles, and voices as entities under `entities/**/*.xml`. These are global Library files, visible from every canvas.
- Save each generation recipe as XML under `canvases/<canvas>/nodes/<id>.xml` on its production unit's canvas; writing the node XML creates the generation card automatically. Use `moveCanvasNodes` when an explicit position is needed. When the canvas also needs a readable copy, add a `note` node with `addCanvasNode` and put the same text in `data.text`; the node XML is the source of truth, so update the note from it when the file changes instead of editing only the note.
- Never place a `ref` or `group` card on a canvas to represent a shared character, scene, style, or result. Reference Library entities from node prompts/inputs and let the derived reference rail show them. Text generation nodes may reference documents, which expand into the prompt without a rail card. To reuse a result in another canvas, promote it into an entity variant (Save to entity or Save as new variant) and reference the entity; never copy node IDs or node files between canvases.
- If a write fails, keep the semantic file where it is and report the exact path.
- Each saved prompt or asset description must stand on its own, even in a file with multiple items. Include the body in place of "see the conversation" or "same as above".
- Read back the full text from the semantic file, the canvas note node, or the working draft after writing to each destination. Compare it word for word with the approved source and fix any difference. One typo calls for checking every file written in the round. Update any existing project state doc at the same time and verify that every location you report can be opened.

**Without a full-episode storyboard, do not write the first video prompt.** If the user says "write the first one and let's see", still write and save the full-episode storyboard first (seconds per shot, verified total, grouped into clips), then write clip 1; do not skip this to save space. Deliver the full-episode storyboard in a separate round, say "The storyboard is ready; next round I'll write the first clip", and do not squeeze it into the same round as clip 1. In the same round that clips are packaged, return to the asset table, replace "to be decided after packaging" with the actual clip count, and update the image count accordingly.

**Delivering a prompt = saving the full text + attaching a self-check in the reply.** Write the self-check one item per line according to the "Delivery self-check" list in the chosen model's structure rules, with the same number of items as the list (count the lines before delivery); do not merge it into a paragraph; write one line per shot for "opening | first beat". Give one basis per item (for example, "Dialogue: fastest line 30 characters / 7 seconds, about 4.3 characters per second"); write "not checked" for anything unchecked. If the self-check says "compared word for word", you must actually have read that file in this round; if not, write "not checked". A prompt without a self-check does not count as delivered.

Inside a generation node's `<prompt>`, write semantic `@{...}` references only; the compiler renders model-native markers automatically. Never hand-write those markers in XML source. For an uninterrupted same-camera continuation of any duration — including a short clip continued into another short clip — read [long-video-chaining](../../../long-video-chaining/SKILL.md) on demand; it also covers shots over 15s and multi-segment continuity. A cut, reverse angle, or intended time skip does not require same-camera handover wiring.

## 7. Checking generation status

Do not poll proactively. Repeated reads of canvas, node, or task status consume model calls without advancing production.

Check generation or render status through the canvas nodes or the Task Center only at four moments. Read back writes separately to verify that the saved content matches the source.

1. At the start of work, read the current state once
2. Before changing something based on the current nodes, read once
3. When an error occurs, or when you suspect another operation changed something, read once
4. Before delivery acceptance, read once

Do not check at other times.

**How to wait after submitting generation:**

- **By default, do not wait.** When submission succeeds, end the round and tell the user: "Submitted; it will appear on the canvas when it's ready. Tell me when you see it and I'll continue." When they speak next, read the result once.
- **When this round must continue with the result** (they said "continue as soon as it's done"): do not sleep or hold the turn open. The app shows live generation state in the Task Center (the `Tasks` entry in the status bar); the Agent has no media-task wait tool. When the result appears, read the adopted output record once: `canvases/<canvas>/results/<node-id>.json` for a media result or `canvases/<canvas>/results/<node-id>.md` for a text result, with `read`; `getCanvas` re-reads the canvas layout if the node position matters. If the task is still running after that single read, end the round as in the previous item and do not loop "read once, sleep once".
- If the output record does not exist yet or the Task Center still shows the task as running, treat it as the default no-wait case. If the same action fails once, report it or change the approach first; do not repeatedly retry and refresh: when the same call errors, do not resend it unchanged; adjust parameters once according to the error message and try again, and if it still fails, stop and tell the user where it is stuck.
