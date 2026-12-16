# Agent harness evaluation

Analyze OpenFlow native session JSONL and collected harness runs offline, compare fixed-model variants, and keep prompts, commands, file bodies, error messages, raw paths, session IDs and directory names out of reports. The scripts use only the Python standard library and start no model or network call.

## Scenarios

`cases.json` defines the fixed task set. Prompts name the semantic target and XML elements rather than exact file paths, so discovery work stays measurable.

| ID | Task |
|---|---|
| `known-file` | Edit a specified text fragment in a given known project file. |
| `single-target` | Change one explicit `@{...}` target's variant display name. |
| `insert-prefix-13` | Insert one shared prefix at the start of `<prompt>` in 13 generation nodes (`nodes/*.xml`). |
| `rename-22` | Change each single-variant role's only variant display name to `默认`, keeping IDs and all references unchanged. |
| `ambiguous` | Change one ambiguous display name after confirming the unique target. |
| `concurrent` | Resolve a revision conflict between two edits to the same file. |

Compare `baseline`, `routing`, `baseline-optimized` and `combined` with the same model, permissions and history. A task whose configuration differs is reported as not compared, and a task whose model, permissions or history is `unknown` is not compared.

## Inputs

`analyze.py` reads native session JSONL (`format: openflow-session`) only. A file may contain multiple user tasks, and forks are separate files that reference their parent through `forked_from`.

```sh
python3 docs/migration/evals/agent-harness/analyze.py <runs-or-sessions-directory>
python3 docs/migration/evals/agent-harness/analyze.py <runs-or-sessions-directory> --json
python3 docs/migration/evals/agent-harness/selfcheck.py
```

Without `run.json`, every native session folder is split by user message boundaries. Each user task is labeled with a stable hash, not a directory or prompt, and fork history is deduplicated by call ID and assistant entry ID. Calls are assigned to the task of the user message that preceded them in their branch.

With `run.json`, the directory is a harness run. Explicit `startedAt` and `finishedAt` bound the task window: historical user messages, calls and assistant rounds outside the window are excluded instead of replacing the run start. A timed run yields one scored task for its window, merging all session files in the directory rather than creating a copy per session root. If a run has no time window, its sessions are grouped and split by user message; manifest status and correctness apply only when a task contains one user task.

`run.json` carries the minimum metadata:

```json
{
  "task": "known-file",
  "variant": "baseline",
  "model": "fixed-model-id",
  "permissions": "workspace-write",
  "history": "fresh",
  "status": "completed",
  "changed": true,
  "correct": true,
  "startedAt": "2026-01-01T00:00:00.000Z",
  "finishedAt": "2026-01-01T00:00:01.000Z"
}
```

`run.json` fields are trusted display metadata supplied by the collector, not validated observations. Use only non-sensitive labels in them: reports copy the task, variant, model, permissions, history and status labels, so never put prompts, commands, file bodies, raw paths, session IDs or secrets in any field. `modifies: false` marks a read-only task. `changed` and `correct` come from the external scorer; missing values stay unknown. Task labels fall back to a hash, and variant/model/permissions/history fall back to `unknown`; directory names are never used.

## Observation contract

The optional timing and detail fields read from the native session items are:

| Field | Meaning | When absent |
|---|---|---|
| `item.toolElapsedMs` | Non-negative integer milliseconds from tool start to result, including approval wait. | Elapsed and actual tool time are `n/a`. |
| `item.approvalWaitMs` | Non-negative integer milliseconds of approval wait inside `toolElapsedMs`. | Approval wait is `n/a`; `0` is a measurement, absence is not. |
| `item.details.revision` | Exact file revision for a successful `read`. | Re-reads are reported as unknown-revision repeats, not exact duplicates. |
| `item.details.status` | Mutation outcome, such as `committed`, `unchanged`, `failed` or `conflict`. | Missing evidence is reported as unknown and is not a proven commit. |
| `item.details.transaction` | Project transaction ID for a managed commit. | The write is not a proven transactional commit. |
| `item.details.files` | Changed file entries for managed `apply_patch` commits. | Commit evidence is incomplete unless `published` provides changes. |
| `item.details.published` | Changed entries for semantic mutations such as `semantic_rename`. | Commit evidence is incomplete unless `files` provides changes. |
| `item.details.code` | Stable error code. | Only structured codes are counted; error text is ignored. |
| assistant `item.usage` | Input, output, reasoning, cache-read and cache-write tokens. | Tokens are `n/a`. |

Approval wait is never inferred from adjacent record timestamps or the gap between a call and its result. Actual tool time is `toolElapsedMs - approvalWaitMs` only when both fields exist and are ordered. Unmeasured calls are excluded from timing totals; coverage beside each value shows how many calls were measured.

## Commit evidence and metrics

A write is a proven transactional commit only when a mutating tool result is not `isError`, has `details.status == "committed"`, a non-empty `details.transaction`, and a non-empty `details.files` or `details.published`. Mutating tools are `edit`, `write`, `semantic_rename`, `apply_patch`, `addCanvasNode`, `updateCanvasNode`, `deleteCanvasNodes`, `moveCanvasNodes` and `setCanvasViewport`.

`apply_patch` with a transaction is transactional, not a non-transactional write. Failed, conflict and unchanged results are not modifications, and `isError: true` is never counted as a commit even if a receipt claims one. Failed `apply_patch` calls are counted from `isError` or a `failed`/`conflict` receipt independently of their structured error code, so renamed `patch.*` codes cannot look like an improvement; historical `invalid_command` counts and all structured codes remain reported alongside. A successful `apply_patch` without a transaction/status but with files is counted as an unmanaged write, not a proven commit. Other successful writes without complete evidence count as unknown write evidence. Shell tools (`exec_command`, `write_stdin`) are checked by a write-pattern heuristic that reports potential risk only, not proven writes; command text is never reported.

| Metric | Definition |
|---|---|
| Official `ttfm_ms` | Measured only when a run manifest says `status: completed`, `changed: true` and `modifies` is not false; time from the task start to the first proven transactional commit result. Failed, unchanged, non-modification, unknown status and unknown changed/score cases are excluded or unverified, never guessed. |
| Observable first-commit ms | Time from the task start to the first proven commit, reported even when official TTFM is unverified. It is not a substitute for official TTFM. |
| Calls before first commit | Calls completed before the first commit result, ordered by result time and branch position, not by same-batch call start time. Calls without results are counted separately. Calls outside a run window or in another user task are excluded. Comparisons take the median of this value over officially measured tasks only; each task still reports its observable value. |
| Model rounds | Unique assistant message IDs in the task after fork deduplication. |
| Total time | Window end minus task start for bounded runs, otherwise last task activity minus task start. |
| Duplicate reads | Successful reads with the same path fingerprint, revision and normalized scope. Missing offset means offset `1`, so an absent offset and an explicit `1` match; different ranges do not. Missing revisions are counted as unknown-revision repeats only. |
| Tokens | Per-task sum over unique assistant messages; `null` when no usage record exists. Comparisons use per-run token medians with sample counts instead of summing unequal runs. |
| Accuracy | `correct: true` over tasks with a known `correct` value; unknown counts stay separate. |
| Failure metrics | `read_required` and `invalid_command` count structured codes ending in `.read_required` or `.invalid_command`; `failed_apply_patch` counts failed or conflict `apply_patch` results by `isError` or receipt status independently of the error code; other structured codes are listed without messages. |
| Writes | Counts of transactional commits, unmanaged writes, unknown write evidence, failed writes, unchanged writes, missing write results and potential shell write risk. |
| Unobservable items | Per-task flags such as missing approval wait, tool elapsed, actual tool time, read revision, result, official TTFM, correctness, shell command or log lines. |

## Privacy

The analyzer reads logs in memory and writes no files. Reports contain task and variant labels, configuration labels, counts, durations, internal hash-based path comparisons and structured failure codes. They never contain prompts, assistant text, file bodies, tool arguments, commands, error messages, raw paths, session IDs or directory names. The fixture logs under `fixtures/` use synthetic placeholder content; raw collected logs stay outside the repository and are not committed.

## Limitations

* Native OpenFlow sessions only; OpenCode event logs are not parsed.
* The shell-write metric is a heuristic and can miss indirect scripts or flag quoted text.
* `setCanvasViewport` and unmanaged patches may lack transaction details; they are not counted as proven commits.
* Duplicate-read fingerprints use the path spelling in the log; relative and absolute spellings for the same file do not match.
* Official accuracy and TTFM require the external scorer's manifest values. Observable first-commit time is reported separately.
