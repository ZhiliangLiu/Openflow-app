# Canvas and delivery

A few things that easily go wrong when S5–S7 run on the Openflow canvas: how to read the canvas, how to handle truncation, how confirmation, authorization and adoption are kept apart, how a prompt is treated as a versioned file, and how the ledger and delivery are recorded.

Two general rules: **do not poll** (read only at four moments — when starting work, before changing a node, on an error or a suspicion of modification, and before delivery; after submitting a generation, by default end the turn and do not repeatedly check status, and when you must wait use one long wait instead of repeated reads); **ask before generating**. Organisation, naming and layout of canvases and assets follow the project `AGENTS.md`.

## 1. How to read the canvas

Do not read whole-canvas snapshots. Drill down in four levels and stop when you have enough:

1. Take only the current canvas's **overview**.
2. **Locate target nodes** by name, type or selection state.
3. If the node IDs are known, **read the necessary fields directly**; for edges query only local incoming or outgoing edges.
4. To change node content, then look up node functions and the full field structure.

- Node details give only label, type and position by default; ports, body text and outputs must be selected explicitly, and field filtering only takes effect when the corresponding group is selected. Node types may carry a runtime prefix; do not hard-code them.
- Handle whole-canvas tasks in batches, keeping only the current batch, a summary and the cursor in context.
- By default reuse the current project and current canvas; when a ledger exists, check the binding. When a vague "continue" meets several possible targets, ask first. After creating, switching or renaming successfully, use the returned new ID, not the old one.
- Save text-node bodies through node functions; read file paths from fields the node actually returns and do not assemble them yourself.
- After writing, read the node's full text back and compare it word for word with the source text. Long-text transcription easily produces wrong characters ("armpit" 腋下 written as "brain-under" 脑下); when there is a discrepancy, rewrite the node and do not treat it as a display problem.

Tool names and caps change with the host version; what carries over is this order and these boundaries.

## 2. Truncation is not evidence

Truncation is a normal return, not a failure; but truncated content cannot count as complete evidence, and a truncated receipt does not mean only half the work was done.

- For reads, continue paging with `hasMore` / `nextCursor`; **an empty result with `hasMore` true still needs to continue**. Keep the original query parameters and change only the cursor; if the cursor expires, query again.
- Total fields are canvas totals, not hit counts; selection state is a live filter, not a frozen snapshot.
- When a field inside a node is truncated, query only that node and continue with that item's own path and offsets, without the original cursor; no next offset means the end.
- Deduplicate bulk operations first, and split into batches by the host's current per-batch cap (as the tool description states).
- The ID receipt of a structural operation may be shortened. This affects only the returned list and does not mean only part was completed; **do not repeat a write operation to get a complete receipt** (it would run twice); verify with read-only tools instead.

## 3. Keep confirmation, authorization and adoption separate

Three kinds of decision, and neither of any two may stand in for the third:

**Content confirmation**: show a substantive stage result (script, asset plan, storyboard) and ask whether it needs adjustment. Content the user has explicitly approved, and a continuous production scope, carry straight over; do not turn every tool call into a question.

**Generation authorization**: before generating, prepare a reviewable plan with all six items — **object and count, model, complete prompt, actual references, specifications, number of runs**. Say three things to the user in plain language: what will be generated, how many images or clips, and what it is meant to confirm, plus one sentence that it "will consume compute" (state the amount when you can find it, otherwise say "compute consumption unknown"); put the remaining items in the ledger and give them when asked, without reciting model names and parameters word for word. Do not ask again node by node for the same plan or the same batch; added quantity, a changed plan or an extra retry all require rechecking authorization. An ordinary "continue", silence or a form failure is not new authorization.

**Result adoption**: record "adoption decision + problem feedback + end state". A successful tool return does not mean acceptance passed: reading an image must verify identity, count, required views, clothing and objects, and readable text. A file path, a player, the existence of a file or one still frame proves nothing about having watched the whole film or heard the audio track; state honestly what you cannot check and ask the user to preview and give feedback.

**Read the scene once more before executing**: after the user replies with authorization and before actually executing, read the canvas and configuration again and compare the six authorized items. Execute if they still match; if not, show the differences again and reconfirm. Do not use "already confirmed" to execute a configuration that was later changed in the UI.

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

For production across turns, use a concise status file plus a canvas overview node to record facts and indexes; the substantive content stays in its own nodes and is not copied into the ledger. Prefer an existing project ledger. Add records only when real results exist; do not pre-build empty tables.

| Table | Fields | When to record |
|---|---|---|
| Deliverable | Identifier, use/scene, version, canvas/node, body or media path, adopted fixed version, input dependencies, state and basis for confirmation | After any deliverable is produced |
| Generation attempt | Attempt identifier, asset/segment and node, prompt snapshot, model and full parameters, reference files with order and purpose, authorized scope and remaining runs, return value and actual file | Before and after every generation |
| Segment adoption | Segment and plot range, generation attempt used, adoption decision and intended interval, actual end state, checked/unchecked items, downstream dependencies | Every time adoption is decided |
| Delivery | Actually delivered files and index, scope generated/adopted/composited/collected, missing items and inputs needed to continue | When reporting completion or delivering |

A path you claim exists must come from a real read, write or node return. A local attempt identifier is only a record and must not be treated as a task ID the host never returned.

**At delivery, distinguish four states**: segments generated, segments the user adopted, the composited film, and collected copies. Without a compositing or export tool, deliver the existing results and gaps honestly and do not say "the film is finished". A generation status showing "in progress" means only that it has started; you cannot claim completion. If it cannot finish within this turn, close out the turn with a clear statement of the current state and the point of continuation.

Deliver multiple versions (main cut, clips, vertical, silent) one by one, each accepted, completed and recorded separately.
