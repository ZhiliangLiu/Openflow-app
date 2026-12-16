# Agent harness evaluation

Run the offline analysis over collected agent session logs and compare baseline, routing, baseline-optimized and combined harness configurations without reporting prompts, commands, file bodies or raw paths. This directory holds the metric definitions, the optional observation fields the analyzer reads, six fixed scenarios, a small self-check and a sanitized log sample; it does not start paid model runs.

## Scenarios

`cases.json` defines six scenarios, and the fixture sample covers all six. `mutationTargets` is the number of distinct edits the scenario expects; it is metadata for collection and scoring, not an input to the metrics.

| ID | Target | Purpose |
|---|---|---|
| `known-file` | 1 file | A known source path avoids discovery reads. |
| `single-target` | 1 target | Resolve and edit through one explicit `@{...}` target. |
| `insert-prefix-13` | 13 nodes | Insert one shared prompt prefix into 13 generation nodes. |
| `rename-22` | 22 variants | Rename 22 single-variant IDs and update references. |
| `ambiguous` | 1 target | Resolve an ambiguous name, or fail with a stable code. |
| `concurrent` | 1 file | Resolve a revision conflict between two edits. |

Every comparison fixes the model, permissions and history across the variants being compared. The variants are `baseline`, `routing`, `baseline-optimized` and `combined`. A run whose model, permissions or history differs from another run of the same task is listed under configuration mismatches and is not compared.

## Run layout

The analyzer takes a directory containing one subdirectory per run. Each run directory has a `run.json` manifest and one or more `.jsonl` session logs. A run may contain a fork as a separate `.jsonl` file in the same directory.

```text
<runs>/
  <variant>/
    <task>/
      run.json
      session.jsonl
      fork.jsonl
```

`run.json` carries the minimum metadata the logs do not already hold:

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

| Field | Meaning |
|---|---|
| `task` | Scenario ID from `cases.json`. |
| `variant` | `baseline`, `routing`, `baseline-optimized`, `combined` or another label. |
| `model`, `permissions`, `history` | Fixed conditions used for comparison. Missing values are reported as `unknown` and do not compare with known values. |
| `status` | `completed`, `unchanged`, `failed`, `aborted` or `error`. Missing status is `unreported` and excludes the run from TTFM. |
| `changed` | Whether the task changed the project. `false` excludes the run from TTFM as unchanged. |
| `modifies` | Optional. `false` marks a read-only or non-modification task whose TTFM exclusion reason is `non_modification`, distinct from an edit that left the project unchanged. |
| `correct` | Whether the task result passed its scorer. Missing or `null` is reported as unknown and excluded from the accuracy denominator. |
| `startedAt`, `finishedAt` | Optional task bounds in ISO 8601 or Unix milliseconds. When absent, the analyzer uses observed log timestamps. |

`changed` and `correct` come from the task scorer, not from the model's answer. A run can be `completed` and `correct: false`; it then has a measured TTFM if it made a valid commit, and it counts as wrong in accuracy.

## Observation contract

The analyzer reads OpenFlow native session logs (`format: openflow-session`) and OpenCode `events.jsonl` logs. Native logs supply tool calls, results, assistant usage, user turns and fork records. OpenCode event logs supply tool states, step finishes and tokens. Existing legacy logs without the optional fields remain readable; fields that are absent are reported as unobservable, never as zero and never inferred from the gap between adjacent records.

The added timing fields are two integers on the native `toolResult` item and carry no bodies, commands or paths; the analyzer also reads existing detail fields on tool results:

| Field | Meaning | When absent |
|---|---|---|
| `toolResult.item.toolElapsedMs` | Non-negative integer milliseconds from tool start to result, including approval wait. | Elapsed and actual tool time are `n/a`. |
| `toolResult.item.approvalWaitMs` | Non-negative integer milliseconds of approval wait inside `toolElapsedMs`. | Approval wait is `n/a`; `0` is a real measurement, absence is not. |
| `toolResult.item.details.revision` | Exact file revision for a successful `read`; `details.path` identifies the file. | Duplicate-read detection reports the read revision as unobservable and only counts repeated path plus scope separately. |
| `toolResult.item.details.status` | Mutation outcome, for example `committed`, `conflict` or `failed`. | A successful mutating result is treated as a commit unless `details.published` exists and is empty. |
| `toolResult.item.details.published` | List of `{path, revision}` objects changed by a committed mutation. | Commit detection falls back to the tool name and error flag. |
| `toolResult.item.details.code` | Stable error code, for example `semantic_edit.read_required` or `agent.invalid_command`. | The analyzer scans only error text for a code-shaped token; messages are discarded. |
| `item.usage` on an assistant entry | Input, output, cache-read and cache-write token counts. | OpenCode `step_finish.tokens` is used; missing tokens are `n/a`. |

A native tool result carrying the added fields looks like this:

```json
{
  "role": "toolResult",
  "toolCallId": "<call id>",
  "toolName": "apply_patch",
  "isError": false,
  "details": {
    "status": "committed",
    "published": [{"path": "<project-relative path>", "revision": "<revision>"}]
  },
  "toolElapsedMs": 2400,
  "approvalWaitMs": 1800
}
```

OpenCode tool events already contain `part.state.time.start` and `part.state.time.end`; the analyzer treats their difference as measured tool elapsed, with the approval portion unknown. Native call and result timestamps are not used to estimate tool time or approval wait. `actual_tool_ms` is reported only for calls that carry both `toolElapsedMs` and `approvalWaitMs` and satisfy `toolElapsedMs >= approvalWaitMs`.

Failure codes are counted as one code per unique call. The report names only stable code identifiers; error messages, command text and file content are never included.

## Metrics

| Metric | Definition |
|---|---|
| First valid commit | The earliest successful result of a mutating tool (`edit`, `write`, `semantic_rename`, canvas mutations, or `apply_patch`) with a non-error result. `apply_patch` is also counted as a non-transactional write. A result whose `details.status` is present and not `committed`, `ok` or `success`, or whose `details.published` is an empty list, is not a commit. |
| TTFM (`ttfm_ms`) | Time from the task start to the first valid commit result. Task start is the earliest user message, otherwise `startedAt`, otherwise the earliest log timestamp. TTFM is excluded when `status` is `failed`, `aborted` or `error`; when `modifies` is `false`; when `status` is `unchanged` or `changed` is `false`; when `status` is not `completed`; when no valid commit exists; when start or commit time is missing; or when the result precedes the start. Exclusions are reported in `ttfm_excluded` (`failed`, `non_modification`, `unchanged`, `run_status_unobservable`, `no_transactional_commit`, `start_time_unobservable`, `first_commit_time_unobservable` or `clock_skew`), and an exclusion is not a zero. |
| Calls before first commit | Unique tool calls ordered by start time and branch position before the committing call. It counts reads, queries, failures and shell calls, and excludes the committing call. |
| Model rounds | Unique assistant message IDs across the run and its forks. Copied fork messages share IDs and count once. |
| Total time | `finishedAt` when present, otherwise the latest observed timestamp, minus the task start used for TTFM. |
| `read_required`, `invalid_command` | Counts of calls whose stable code ends in `.read_required` or `.invalid_command`; `semantic_edit.read_required` and `agent.invalid_command` are the expected codes. All observed codes are listed in `failure_codes`. |
| Duplicate reads | Successful reads with the same path fingerprint, the same exact revision and the same scope. Scope is the `(offset, limit)` pair in the tool arguments; a full read differs from an offset or limited read. Re-reads whose revision is missing are counted separately as `rereads_unknown_revision` and never added to `duplicate_reads`. |
| Tokens | Sum of input, output, reasoning, cache-read and cache-write tokens over unique token records. `null` when no token record exists. |
| Accuracy | Number of `correct: true` runs over runs with a known `correct` value; unknown runs are reported separately. |
| Non-transactional writes | `apply_patch` calls plus shell calls (`bash`, `shell`, `exec_command`, `write_stdin`) whose command text matches a write heuristic, such as output redirection, in-place `sed`, `perl -i`, `tee`, `cp`, `mv`, `rm`, `touch`, `chmod`, `chown`, `ln`, `truncate`, `dd`, `install`, `write_text`, `write_bytes` or a Python `open` write mode. `shell_write_calls` is the shell subset. The heuristic can miss indirect scripts and flag quoted text; commands are never printed. |
| Approval wait, tool elapsed, actual tool time | Sum, maximum and measured-call count over the subset of calls carrying the field. Actual tool time is `toolElapsedMs - approvalWaitMs` only for calls with both fields. Coverage is shown beside every value. |
| Calls, missing results, duplicate copies | Unique calls, calls without any result, and repeated call IDs skipped across fork logs. |

A non-modification task has no valid commit and therefore no TTFM; its accuracy is still reported. A missing result is counted in `missing_results`, and the call stays in the call count without becoming a commit.

## Forks and user turns

Calls are deduplicated by call ID across every `.jsonl` file in a run directory. A call copied into a fork keeps its original ID and is attributed to the parent branch; it is counted once in task metrics and skipped in the fork. New calls in the fork have new IDs and count once with the fork branch.

Native fork logs are ordered by the `forked_from.data.session` record or the session header. Each branch reports `fork_of`, assigned calls, new model rounds, total and new user messages, branch TTFM and calls before the branch's first commit, and `follow_up_calls`: calls after the first new user message in a fork. Branch TTFM starts at the branch's first new user message (the task start for the root branch) and uses only commits assigned to that branch, so a fork follow-up is not timed from the original prompt. This separates fork follow-up work from copied history. OpenCode event logs have no fork metadata in the event stream; if they are merged without a parent marker they are treated as independent branches.

## Privacy

The analyzer reads logs in memory and writes no files. Reports contain variant and task labels, model and configuration labels, metric names, counts, durations, stable failure codes and SHA-256 path fingerprints. They never contain prompt text, assistant text, file bodies, tool arguments, command strings, error messages, session IDs or raw paths. The self-check asserts that fixture paths, commands and bodies do not appear in Markdown or JSON output.

Raw session logs can still contain user content and are not committed to this directory. Keep collected logs outside the repository with restricted access and delete them when the comparison is finished. The fixture logs under `fixtures/` use placeholder content only.

## Usage

```sh
python3 docs/migration/evals/agent-harness/analyze.py <runs-directory>
python3 docs/migration/evals/agent-harness/analyze.py <runs-directory> --json
python3 docs/migration/evals/agent-harness/selfcheck.py
```

The first command prints Markdown tables for runs, fork branches, variant summaries, comparable pairs, configuration mismatches, failure codes and unobservable items. `--json` prints the same analysis for a caller that aggregates further. `selfcheck.py` runs the analyzer over `fixtures/` and asserts metric values, fork deduplication, excluded TTFM cases, legacy OpenCode compatibility and privacy properties. It uses only the Python standard library and starts no model or network call.

Collect logs per variant with the same fixed model, permissions and history, then place them in the run layout. The existing [format evaluation runner](../project-model/run.py) shows the repository's OpenCode invocation pattern; its logs can be copied or referenced, but the harness scenarios need their own `run.json`. A paid model evaluation is started only with explicit authorization; this directory does not start one and does not substitute an estimate for a missing measurement.

## Comparison and unobservable items

Within one variant, TTFM, calls before the first commit and total time are summarized with medians over observed runs; accuracy is pooled over known outcomes; token totals are summed over runs with token records; duplicate reads and non-transactional writes are summed. The comparison table pairs a baseline with every other variant that has the same task, model, permissions and history. The baseline is `baseline` when present, otherwise the alphabetically first variant. Deltas are not computed for mismatched configurations; those tasks appear under configuration mismatches.

The report lists unobservable items per variant with the number of affected runs: `approval_wait`, `tool_elapsed`, `actual_tool_time`, `read_revision`, `missing_tool_result`, `first_commit_time`, `total_time`, `tokens`, `correctness`, `shell_command`, `run_status`, `read_path`, `read_scope` and `invalid_log_lines`. A missing value is never treated as zero, and an estimate is never reported as a measurement.

## Limitations and scope

* TTFM ends at the first valid commit result, so approval wait and tool duration before that result are inside TTFM when present in the timestamps.
* The shell-write metric is a text heuristic, not command execution analysis. `write_stdin` input and commands hidden behind script files can be missed.
* OpenCode event logs do not carry read revisions, approval fields or fork records; those metrics stay unobservable for them. Native call and result timestamps are not used to fill the gap. Tool names in OpenCode logs are classified by the same name rules as native logs, without checking OpenFlow transaction semantics.
* Correctness requires the external scorer's `correct` value. The analyzer does not judge whether an edit satisfies a scenario.
* Duplicate-read fingerprints preserve the path spelling in the log; a relative path and an absolute path for the same file are not matched.
* The self-check sample is small and deterministic; it proves the metric rules and privacy output, not statistical significance.
* The analyzer does not implement `multi_edit`, `replaceAll`, batch write or references APIs, does not require a full manifest, and does not add a statistics framework or dependency.
