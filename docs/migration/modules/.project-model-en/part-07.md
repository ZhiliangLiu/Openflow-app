### Format design for LLM editing

Almost every text file in a project is written and modified by an LLM. The conclusions in this section constrain the format choices in the sections above.

#### Candidate format comparison

| Candidate | Escaping pitfalls | Edit locality and diagnostic precision |
|---|---|---|
| XML | A bare `&` or `<` in body text must be escaped, and attributes also have to handle quotes; tags must be paired. | Elements have names and stand alone, so a block can be replaced precisely; attributes, text and references all have byte intervals, and a bare-symbol error can come with a small fix range. |
| Markdown + YAML | Body text needs no escaping; colons, hashes, indentation, booleans and list syntax in metadata easily change the structure. | Prompt body text is the easiest to write; but variants and structured input need nesting, and several equivalent spellings lower the hit rate of string replacement. |
| TOML | Multi-line literal strings suit most prompts, but triple quotes and the interpretation of numbers, dates and booleans still need constraints. | Lists and table headers are easy to locate; reopened tables, interleaved arrays of tables and duplicate keys cause errors that cross sections. The parser can give source intervals. |

**Evaluation.** Entities and generation nodes use XML. The following is the reproducible evaluation design adopted at sign-off; the execution record and limitations are in [Evaluation results](../evals/project-model/results.md).

- 24 fixed typical editing tasks: create, a prompt containing `&` or `<`, replace a description by ID, add or remove one media item, switch the default variant (the current format fixes the base variant, so this task only keeps the frozen sample comparable), change model and parameters, a cross-doc reference, copy a node, and so on; plus 4 reading tasks whose answers are checked directly.
- Each format uses the same semantic fixture, the same context and tools, starting from a clean file, with three rounds per task per format. The three cheat sheets use the same template, each no longer than 320 tokens. The owner specified only OpenCode's Vibe DeepSeek (`vibe-agent/deepseek-v4-1-flash-1017`) with default sampling, to test the format threshold through a weak model's read and write performance in a general-purpose coding tool. The OpenCode version, model, tasks and scoring script are fixed.
- Record parse failures on the first write, semantic errors on the first write, failures after seeing one diagnostic, patch extent and output token count, and check reading-task accuracy. Semantic correctness is compared by AST, not by bytes.
- Decision rule: rank by first-write semantic error rate, parse failure rate and success rate after one fix, in that order. Multiply the difference in first-failure rate between XML and the top format by 24 to convert it into a number of tasks; when it is no more than 2 tasks, keep XML, because the parser and diagnostic implementation already exist; otherwise adopt the top format.
- Sign-off basis: the owner signed off on the complete first round (84 runs) and stopped the remaining rounds. All three formats scored full marks in the first round, the tasks did not discriminate enough, and the result only shows that all three formats meet the weak-model threshold, with XML the baseline kept by rule in a tie; smaller patches and fewer output tokens are only secondary evidence. Harder cross-file edits remain covered by the 3D Agent regression cases.

**Bare `&` and `<` in XML.** When a lexical error can be pinned to the text of `prompt` or `desc`, and replacing just that character with `&amp;` or `&lt;` makes the whole file parse, the diagnostic carries this exact fix. When it cannot be told whether the character is markup or body text, give only the position and a rewrite example. The app does not fix automatically: the fix comes from the Agent's next edit or an explicit user click to apply. Diagnostics plus a fix were chosen over lenient parsing because lenient parsing would give the same file two meanings in the app, in Git and in editors.

#### Machine fields stay out of edit text

Input summaries, take IDs, candidate takes, checkpoints and recipe history live only in `.openflow/tasks/`; Git tracks only the minimal adoption pointer or text in the [output record](#产出记录). The LLM never sees or copies these values. Copying a node file does not copy outputs; when two records point to the same output, report `output_owner_conflict`.

#### Do not silently change bytes the Agent wrote

The app never rewrites a file the Agent has just written: it does not normalize the format, fix automatically, or reorder attributes. The app's own structural changes replace only the relevant fragment, with a definite and stable format, so what the Agent reads afterwards matches what it wrote, and later string replacements do not fail because the format drifted.

#### The write, validate, fix loop

- An Agent write is always published unless there is a revision conflict, a protected path was written (`.git/`, `.agent/`, `.openflow/`, `results/`) or an app-only field of the manifest was modified. A multi-file change is necessarily inconsistent in the middle, so a write is not rejected for diagnostics. A whole-file write computes a text-interval patch against the revision the Agent read and replays it on the latest revision; it counts as a revision conflict only when it overlaps a later change.
- After a write, syntax, duplicate ID, unknown parameter and broken-reference diagnostics run synchronously against the just-published content and the latest snapshot, and the results go in the same tool return: the written revision, plus `file:line:column [code] message`, with a concrete replacement suggestion where one can be given, for example 「是否想写 `@{linxiao/default}`？」 (Did you mean this reference?). Errors touched by this write are listed first, at most 20, with the omitted count and how to query further. Diagnostics that depend on media facts may be marked `pending` and queried later.
- On a revision conflict, return the current revision, the current content (with a readable fragment range when it exceeds the tool limit) and the conflicting fields, so the Agent does not retry blindly with old content.
- When the Agent changes a root ID by hand and breaks references, if two revisions of the same path uniquely prove this was a rename, offer 「修复上次改名的引用」 (fix references to the last rename); otherwise offer Relink candidates. To change a definition and every use of it, always go through `semantic_rename`.

#### No guessing

- `semantic_query` returns valid symbols, members, available selectors and usable new ID suggestions (not reserved) with short fields, supports search and pagination, and defaults to 20 entries. Entity members put `id: "default"` first, mark `is_default: true` and give the bare root `canonical_address`; alternative variants give an explicit address, and `default` never enters ID suggestions. Video frame selectors are returned in the order starting with `first`, `last`. On create and rename, the transaction still verifies uniqueness.
- `semantic_rename` is the only semantic multi-file rename tool. The base variant's reserved ID `default` must not be used as a rename source or target.
- Inject a cheat sheet of no more than 320 tokens into the system prompt; a turn has at most 20 data cards, with at most 2,000 tokens of text in total; visual attachments follow the model's and chat's existing budget. The project overview gives the project name, the length-limited `description` (if any), per-category counts and the symbols the user explicitly selected. The description is a reference to project data; the whole file is provided only when the Agent reads it on purpose.

Query responses return `id`, `name`, `aliases` and the canonical address; matching by name or alias keeps all candidates. Entity members are ordered in the following shape.

```json
{
  "id": "linxiao",
  "name": "林霄",
  "aliases": ["Lin Xiao", "小霄"],
  "members": [
    { "id": "default", "name": "少年", "is_default": true, "canonical_address": "linxiao" },
    { "id": "elder", "name": "老年", "is_default": false, "canonical_address": "linxiao/elder" }
  ]
}
```

The cheat sheet's content is as follows; the error examples come from the conformance fixture:

| File / task | Minimal example |
|---|---|
| `openflow.toml` | Editable: `name/aliases/description/cover`, `[creative_defaults]` (aspect ratio, resolution, frame rate, language) and the paired models in `[model_defaults]`. A node override writes `<params aspect-ratio="9:16" />`. The app writes version, identity and creation source. |
| Entity | `<entity id="hero" kind="character" name="阿罗"><alias>Hero</alias><variant id="default" name="日常"><desc /></variant></entity>` |
| Generation node | `<text-gen id="draft" name="Draft"><params provider="p" model="m" /><prompt>@{hero#desc}</prompt></text-gen>` |
| Markdown | `---\nid: script\nkind: script\nname: Script\n---\n## Opening {#s1}\n@{hero}` |
| Canvas | `{"openflowCanvas":true,"version":2,"id":"main","name":"主画布","nodes":[]}` |
| Output | Managed by the app; do not write `results/` directly. |
| Reference | `@{hero} = @{hero/default}`; `@{script/s1}`; `@{shot02#first}`, `@{media:imports/a.mp4#last}`. Names and aliases are for querying, references write IDs; input omits the outer markup; change an ID with rename; escape `&` and `<` in XML. |

#### Structure that is easy to edit

- One object per file; files are small, lines short, nesting shallow and order stable.
- The base variant keeps the fixed ID `default`, and every alternative appearance is addressed by its own variant ID. 「设为默认」 (Set as default) is removed, which keeps base references stable and saves rewriting project-wide references when IDs would be swapped. The user can edit the base description and media.
- The main media is still the first media item in the variant: this matches the gallery's drag-to-reorder gesture, and a single media item is usually one line, so moving it costs little.
- Prompts may span multiple lines; parameters may put one attribute per line; media records stay flat. Canvas JSON is indented two spaces, has a fixed key order and never inlines large data.

### Project transactions, WAL and session undo

**Transactions.** A `ProjectTransaction` corresponds to one gesture or one explicit command and consists of a set of patches. There are four kinds of patch, each with a precondition:

| Patch | Addressing and precondition |
|---|---|
| Structured field | XML is addressed by root, member and field, Markdown front matter by key, and canvas by node ID and attribute; carries the expected old value. |
| Text interval | Addressed by interval, with the expected original text and surrounding context; used for Markdown body text, prompt body text and the Agent's text edits. |
| File create, delete, move | Carries the expected file identity and content revision (creation requires the target not to exist). |
| Media inbound, outbound | Carries the path, content hash and trash entry. |

The single-project write queue serializes transactions by authorization epoch. Every patch is validated against the file's latest revision: non-overlapping changes replay safely; overlap, a missing anchor or an unprovable position counts as a conflict. Adoption, rename and role binding re-check semantics after replay. Operations that need to scan the whole project (such as rename) also check the directory listing and watcher generation, and recompute or report when they find external changes.

**Write timing.** Creation allocates an ID and queues the write immediately; a creation with a mount and the mount are in the same transaction. The UI updates memory first, and the new card shows 「保存中」 (Saving). Text input is merged to disk when idle for about 300 ms or on blur; a run, rename, manual save, project switch and undo all flush first. A drag writes only on release. After each viewport gesture, the final viewport is merged into local state. A failed write keeps the buffer and does not overwrite the on-disk version.

**Publishing.** A transaction that touches only one file uses `workspace`'s existing `write_checked` for atomic replacement, with no journal; this covers the great majority of typing flushes. A transaction that touches multiple files or moves media goes through the write-ahead journal:

| WAL stage | Action |
|---|---|
| Prepare | Stage the new content and the necessary before/after images or move records on the same volume, record the transaction ID, paths, file identity, revisions and fingerprints, and persist the intent and directory. Enter the decision only after every file check passes. Cancellation is possible before the decision. |
| Publish | Synchronously write the commit marker, verify and replace each file in a fixed order, then sync the affected directories. Publish the in-memory snapshot and events at once. The watcher defers reads of paths in in-flight transactions. |
| Recover | After opening the project and taking the lease, replay the journal first. Records without a commit marker discard their staged content; records with a commit marker continue idempotently from the before and after state. When content written by a third party is found, keep the file and the recovery evidence, show the recovery screen and pause writes that depend on these files. Clean up the journal only after a full publish. |
| External processes | The lease only serializes Openflow's own writes. Git, an editor or a shell may see intermediate states on disk; checked replacement, before/after revision checks and conflict preservation are the fallback, and an independent external process cannot see cross-file atomicity. |

**Undo stack.** Each open project session has one undo stack, recording in the order things happen:

- Each user gesture or command: create, delete, edit a variant, reorder media, bind a role, draw a connection, rename, adopt, restore a version, canvas operation.
- All file writes of each Agent turn, combined into one step when the turn ends, shown in the menu as 「撤销 助手修改 N 个文件」 (Undo the assistant's changes to N files).
- Consecutive text flushes of the same field or the same doc, combined into one step until focus leaves or another file changes.

Operations that do not enter the stack include viewport and panel adjustments, files changed by shell commands (learned through the watcher), Git operations and external editor changes. When focus is in a text editor, `Cmd/Ctrl+Z` undoes only that editor's own history (including IME composition), matching current rich-text behavior; when focus is not in a text editor, it acts on the project stack. Merging intervals and the trade-offs of cross-file transactions are in [Z8](#参考-zed-的实现).

Undo and redo both apply the inverse or forward patch to the latest content and go through the same publishing path. A new user action or Agent step truncates the redo stack. If any patch conflicts, the whole step does not run, its entry stays on the stack, and the app shows which file is occupied by what change; the user can choose 「丢弃此撤销项」 (Discard this undo item). A paid task is not rolled back by an undo; outputs and media in the trash can be restored with the inverse patch. The stack keeps at most 256 steps or 64 MiB of inverse patches, whichever comes first. It is cleared when the project closes; history across sessions comes from Git.

**Concurrent editing.** When the user and the Agent change different fields of the same file, they merge automatically by field. When they change the same field, the later party conflicts: the Agent receives the conflict and the current content; the user sees 「已被助手修改」 (Changed by the assistant) in the Inspector or editor, can compare the diff and then choose 「保留我的」 (Keep mine) or 「采用磁盘版本」 (Use disk version), and the revision is re-checked after the choice.

