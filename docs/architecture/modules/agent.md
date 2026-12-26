# `agent`

> Priority: P1　Owner agent: unassigned　Type: business crate　Location: `crates/agent/`

This spec defines the runtime contract, session file format and module acceptance for `crates/agent/`. The turn loop, tool framework, command and patch tools, context compaction and subagent orchestration are written by Openflow; the macOS Seatbelt policies are taken from OpenAI Codex's (hereafter Codex) Rust implementation and copied per the [Codex source](#codex-source). Session storage, teams, automation, prompts and host ports are written by Openflow. Implementation is in the [agent work order](../../migration/tasks/agent.md).

## Responsibilities

The agent's **runtime**: sessions, context, model stream consumption, tool orchestration, commands and patches, subagents, teams, automation, cancellation. Model requests go through `providers`.

- **Sessions**: create, continue, branch, compact, retry, cancel; sessions use Openflow's JSONL record-log format, see [session files](#session-files).
- **One conversation turn**: Openflow's turn loop, modeled on Codex: assemble the system prompt, skill catalog and context, call the model, process thinking, text and tool calls until done or interrupted.
- **Tool orchestration**: tool registry, routing, orchestrator and parallel scheduling, modeled on Codex. Host tools are injected through the `Tool` trait and support authorization, timeouts, cancellation and asking the user.
- **Todo checklist**: `update_plan` lets the model maintain a visible step list, delivered to the interface with `Checklist` events.
- **Commands and patches**: `exec_command` and `write_stdin` run commands inside the macOS Seatbelt sandbox, and `apply_patch` modifies workspace files through the `WorkspaceFiles` port. Only a command that leaves the sandbox asks the user.
- **Message queue**: new messages received during a run are divided into "steer" and "followUp" and can be edited, taken back and reassigned. The queue is held by the Openflow layer and delivered at Codex's turn injection points.
- **Plan mode, goal mode**: plan mode explores read-only and submits a plan; goal mode advances round by round until completion, pause or blockage.
- **Subagents and teams**: Codex multi-agent v2 spawn, messaging, waiting and interruption; team members map to agent roles; reports and peer messages.
- **Automation**: scheduled tasks (once, interval, daily, weekly), claim-based deduplication, run records.
- **Run assembly**: each run obtains tools, resolves the model and obtains the execution environment by scope; all through ports.
- **Events**: emit a unified event stream for `ui` to render.

## master reference

Paths are relative to the repository root; view them with `git show master:<path>`. Event sets, queue semantics, prompts, and the field semantics of teams and automation are checked against `master`. Session files written by `master` (tree JSONL based on `@earendil-works/pi-coding-agent` 0.85.1) are not migrated, see [session files](#session-files).

| Path | Content | Keep | Discard |
|---|---|---|---|
| `apps/server/src/agent/runtime/types.ts` | `AgentEvent` union: `plan`, `goal`, `goalRound`, `text`/`thinking` (`blockId`, `delta`, `content`, `done`), `retry`, `compaction`, `tool`, `canvasCall`, `question`, `error`, `session`, `userMessage`, `subAgent`, `subAgentEvent`, `report`, `agentMessage`, `accepted`, `queue`, `stats`, `done`; `AgentSchedule`, `AgentAutomation*`, `AgentGoal`, `AgentMention`, `AgentSubAgent`, `AgentQueue`, `AgentStats`, `AgentContext` | event set and field semantics (`ui` depends on them); the four schedule kinds; goal states `active/paused/completed/blocked`; subagent states `running/completed/error/limited/cancelled/inputRequired` | the form in which `canvasCall` calls back the HTTP bridge (replaced by an `app` port) |
| `apps/server/src/agent/runtime/sessions.ts` | Active session and run registration, stop, queues (take back, change to steer), commands (plan, goal), subagent updates, user message validation (at most 20 attachments, types limited to images, video, `text/plain` or readable documents), `getAgentTaskId` (task boundary: user message, `openflowDeletedUser`, goal round, peer message that starts a new turn); session files under `<workspace>/.agent/sessions/<name>.jsonl`, names matching `^[\w-]+\.jsonl$` | session directory, file name rules, task boundary rules, queue semantics (a message already taken but not yet displayed cannot be edited again), registration at request entry (stop can cover authorization and initialization), no task recovery after process exit | SDK details of file locks and the single-process assumption |
| `apps/server/src/agent/runtime/prompt.ts` | Default system prompt (Openflow creative partner), reply language rules, `buildSystemPrompt` (skill catalog, platform, time, conditional blocks and interpolation, single-level conditionals only), length limit 50000 | prompt content and limit; replies follow the user's language and script for the turn | none |
| `apps/server/src/agent/runtime/model.ts` (`getAgentModelConfiguration`), `apps/server/src/agent/runtime/requests.ts` (`configureAgentRequests`) | Model configuration assembly: `thinkingLevel` `off` when the model has not declared an `off` tier is treated as unspecified; specifying a tier the model does not support returns 400 `UNSUPPORTED_REASONING_EFFORT`; when unspecified the effective tier is `off` and `openflowReasoning` writes `null`. Request configuration: retries and backoff (a failed fragment is replaced only when the next generation actually starts, and only queued steering user messages can wake the backoff), request body and image size limits, image attachment handling, uploaded file IDs not counting against the inline budget, not waiting for pending returns on stop | tier semantics, budget rules (partly moved into `providers`); retry cadence and backoff are decided by Openflow's retry logic | Pi's hook mechanism |
| `apps/server/src/agent/runtime/plan.ts` (`createPlanTool`), `apps/server/src/agent/runtime/goal.ts` (`applyGoalCommand`) | Plan mode: read-only after activation, calls `exit_plan_mode` to submit Markdown once the plan is complete, and executes only after approval; goals: `id`, `revision`, `objective`, `status`, `rounds`, `maxRounds`, `reason`, `running`, the `create` command needs no reference; `edit/pause/resume/clear` require a matching `id` and `revision` | the whole state machine and optimistic concurrency (`revision`) | none |
| `apps/server/src/agent/runtime/subAgent.ts`, `apps/server/src/agent/runtime/delegation.ts`, `apps/server/src/agent/runtime/agentTeam.ts` (`getAgentTeam`) plus `apps/server/src/agent/tools/subAgent.ts`, `apps/server/src/agent/tools/agentTeam.ts`, `apps/server/src/agent/tools/report.ts` | Subagents, teams, delegation and cumulative usage | authorization, reports, peer messages, `inputRequired`; pausing the rest of the batch when a question is asked | none |
| `apps/server/src/agent/runtime/automations.ts` (`readStore`, `saveStore`, `launch`, `execute`, `restoreSchedule`, `startAutomations`, `stopAutomations`), `apps/server/src/agent/runtime/schedule.ts` (`automationSchema`, `nextScheduleAt`) and `apps/server/src/agent/tools/automation.ts` (`manageAutomation`) | Automation format validation, claiming, scheduling, manual dispatch, shutdown and recovery; the `manageAutomation` tool actions (`list`, `create`, `edit`, `pause`, `resume`, `run`, `cancel`, `delete`), `destination` (`current`, `new`), `after` relative-seconds scheduling and revision validation | single committed run ID, manual queue request and next time; recompute after system time changes, retry later when the session is busy; restart marks interrupted | SDK calls and the implementation that accounts synchronously in a single JS event loop |
| `apps/server/src/utils/conf/index.ts` (`configDirectory`, `config`), `apps/desktop/src/connection.ts` (`createDesktopConnection`) | Settings data directory and the timing of desktop scheduler start and exit | the automation file is a sibling of `settings.json`; lifecycle driven by the host | the HTTP host |
| `apps/server/src/agent/runtime/mentions.ts` (`snapshotMentions`), `apps/server/src/agent/runtime/imageAttachments.ts` (`getAgentImageReference`, `saveAgentImage`), `apps/server/src/agent/runtime/delivery.ts` (`configureAgentDelivery`), `apps/server/src/agent/mentionFiles.ts`, `apps/server/src/agent/mentionSources.ts` | `@` mentions, image attachment references and message delivery | the data shapes of mentions, external images and message sources | JS SDK hooks |
| `apps/server/src/utils/personalization.ts` (`readDocument`, `saveDocument`, `isMemoryEnabled`), `apps/server/src/agent/runtime/resources.ts` (`createAgentResources`) | Global instructions and long-term memory; the workspace root `AGENTS.md` (root directory only, no scanning into parent directories, treated as empty when missing, errors reported on read failure); the `agentSystemPrompt` setting as the default system prompt | data root path, default toggle, content revisions and prompt injection, `AGENTS.md` read rules, `agentSystemPrompt` | JS SDK resource hooks |
| `apps/server/src/utils/singleAgent/`, `apps/server/src/routes/singleAgent/` (`create`, `run`, `control`, `answer`, `toolResult`) | Temporary conversations: in-memory sessions, client tool callbacks, `pause`/`resume`/`stop`/`close`, answering questions, one run at a time (409), a private directory created for the session under the data directory when no directory is specified and deleted on close; `create` accepts at most 128 `tools`, `systemPrompt` at most 100 000 characters, and client tool parameter schemas at most 100 KB; `run` accepts at most 16 images, 10 MiB each and 64 MiB total, with compaction off by default | all semantics | the HTTP route shell, multi-tenancy |
| `apps/server/src/agent/tools/index.ts` (`createAgentTools`), `apps/server/src/agent/tools/memory.ts`, `packages/tools/` | Built-in tool registration, parameters and execution modes | tool names, descriptions, parameter schemas and parallel or sequential semantics; canvas, workspace, assets, browser and transcoding are injected by `app` | the TS plugin loading mechanism |
| `apps/server/src/agent/skills/index.ts` (`loadAgentSkills`), `apps/server/src/utils/skills/files.ts` (`locate`), `apps/server/src/utils/teams/files.ts`, `apps/server/src/agent/teams/index.ts`, `apps/server/src/agent/teams/remote.ts`, `packages/teams/storyboardTeam/team.json`, `packages/skills/canvas/SKILL.md` | Reading `SKILL.md`, `team.json` (`name`, `displayName`, `description`, `version`, `entry`, `members.<name>.{description, instructions, delegates, tools, skills, knowledge}`, team-private `tools`), `members/*.md`, `knowledge/`; the three in-team tools `teamResources`, `delegate`, `requestInput`; the `/skill:<name>` command | old team and skill files, member tool and resource references | remote teams |
| `apps/server/src/agent/a2a/index.ts`, `apps/server/src/agent/bridge/canvas.ts` (`createCanvasContext`), `apps/server/src/agent/bridge/question.ts` (`createQuestionContext`, `answerQuestion`) | Canvas and question callbacks | tools ask questions, the host passes them to the interface and returns answers to the original tool | the HTTP bridge and A2A |
| `apps/web/src/components/agent/replyStream.ts`, `apps/web/src/lib/agentControl.ts` | Frontend stream event consumption and stop requests | event fields, content increments and cancellation timing as a reference for `app` and `ui` | the web interface implementation |

## Codex source

`codex-rs` in [openai/codex](https://github.com/openai/codex) is Apache-2.0 licensed, with a `NOTICE` at the repository root. Its workspace version is `0.0.0` and `codex-core` does not exist on crates.io (queried 2026-12-07), so it is introduced by copying code. Copying rules are in [crates/AGENTS.md](../../../crates/AGENTS.md#copied-upstream-code).

- **Pinned revision**: `01bc072f45c6283e3af55b9d4ab32f88c9818a91` (`main`, 2026-12-07). Changing the revision is a separate change that updates `crates/agent/UPSTREAM.md` and this section.
- **Copy scope**: at that revision, the turn loop entry `core/src/codex_thread.rs` depends directly on `codex_thread_store`, `codex_rollout`, `codex_history`, `codex_exec_server`, `codex_extension_api`, `codex_models_manager`, `codex_otel` and `rmcp`, and `core/src/session/mod.rs` also depends on `codex_config`, `codex_mcp`, `codex_login`, `codex_core_plugins`, `codex_hooks`, `codex_network_proxy` and other excluded features. The closure covers 482 `core` files (467 non-test plus 15 test files), 244 of which reference excluded crates directly; after truncation it cannot compile without introducing those features. Therefore **the `core` turn loop, tool framework, context compaction and subagent orchestration are not copied**; Openflow rewrites them per this spec.
- **Actually copied**: the three policy files `sandboxing/src/seatbelt_base_policy.sbpl`, `seatbelt_network_policy.sbpl` and `seatbelt_preferences_policy.sbpl` are copied verbatim into `crates/agent/src/codex/sandboxing/`; sandbox invocation, command parsing, patch parsing, the tool framework and subagent tools are written by Openflow, modeled on Codex's `sandboxing`, `shell-command`, `execpolicy`, `apply-patch` and `core/src/agent/`.
- **Path rules**: copied files keep upstream comments and license headers, and the first line states the source path, pinned revision and `verbatim`; adapter files written by Openflow do not go into `src/codex/`, and `src/codex.rs` declares only the copied subtree.
- **Tests**: copied policy files do not bring upstream tests; sandbox behavior is covered by `crates/agent/tests/sandbox.rs` on macOS. Removed or skipped upstream tests are explained in `UPSTREAM.md`.

## Boundaries (what this module does not do)

- **No direct HTTP**: model requests use `providers::TextClient`. The privileged edge between business crates is `agent → providers`, and shared dependencies follow `types` and `logging`. Codex's Responses client is not copied.
- **Does not touch the canvas, files, assets or the browser**: those capabilities are registered by `app` as `Tool` implementations and injected; this module does not know the canvas exists. The scope of child processes started by the command tool and of files `apply_patch` can write is bounded by the workspace root and protected paths given by `ExecutionHost`.
- **The host manages the disk**. Session and automation bytes are handed to `app` through `SessionStore` and `AutomationStore` respectively, and patch writes go through `WorkspaceFiles`, all persisted by `app` through `workspace`. Commands inside the sandbox writing to the project directory is the exception defined in [command execution and sandbox](#command-execution-and-sandbox).
- **Does not render or produce interface copy**: events and errors have only stable codes, and `ui` localizes them. The system prompt is for the model, not interface copy, and stays in this module.
- **Does not implement MCP or browser protocols**: those live in `connectors` and become tools through `app`.
- **The session format is an Openflow record log**: Codex's rollout and state database are not used (both drag in accounts, thread history modes and SQLite), and `ResponseItem` is the subset of the message objects Openflow defines.
- **Does not implement command sandboxes for Linux or Windows**: these two platforms do not register the command tools.
- **Does not do accounts or billing**.

## Allowed dependencies

Internal: `types`, `providers`, `logging`. Third-party:

| Purpose | Choice | Notes |
|---|---|---|
| Async and streams | `tokio`, `futures` | |
| Serialization | `serde`, `serde_json` | session JSONL, automation snapshots and records that explicitly need an exchange format; internal run events need no format commitment |
| Time and scheduling | `chrono` 0.4, `chrono-tz` 0.10 | keep the old scheduling's daylight saving and week ordering; waiting and wall clock are isolated by the `Clock` port, and tests inject a fake clock |
| Turns, tools, commands, patches, sandbox, subagents | Seatbelt policies copied from Codex, everything else written by Openflow, see [Codex source](#codex-source) | do not introduce Codex's network, login and telemetry dependencies |
| Token estimation and compaction triggers | Openflow's context and compaction implementation | actual vendor usage comes from `providers`. The deviation for CJK text is in open questions |
| JSON Schema | an internal draft-07 subset validator | validate parameter types, required fields, enums, objects, arrays and composition keywords for host and Openflow tools; no extra dependency |
| Logging | `logging` | this module does not use `tracing`; logging rules are in the [logging section of the migration rules](../../migration/AGENTS.md#logging) |
| Errors | `thiserror` | |
| Identity and hashing | `uuid` 1 (`v4`), `sha2` 0.10 | session entry IDs, run source IDs, attachment and thinking block content hashes |

## Design

### Layers

```
AgentRuntime (Openflow layer: session table, run registry, queues, commands, event projection, automation)
  └─ Thread (Codex layer: turn loop, tasks, history, compaction, retries)
       ├─ Model adapter (ResponseItem ↔ providers::TextRequest, TextEvent, via ModelStream)
       ├─ Tool orchestration (registry, router, orchestrator, parallel, approvals)
       │    ├─ Built-in tools: exec_command, write_stdin, apply_patch, view_image, multi-agent v2
       │    └─ Openflow tools: host tools, memory, report, exit_plan_mode, goal, manageAutomation, team tools
       ├─ Sandbox (Seatbelt, via /usr/bin/sandbox-exec)
       └─ Session record adapter (ResponseItem ↔ record log, session.rs)
SessionStore port (read/write session JSONL)
AutomationStore port (exclusive scheduling and persistent claims within the same data root)
ModelResolver port (resolve provider, model and tier into ModelSelection)
ToolProvider port (provide host tools per run scope)
ExecutionHost port (workspace root, protected paths, `WorkspaceFiles`)
```

Division of labor between the Openflow layer and the Codex layer: the Openflow layer decides "who may run, with which model, with which tools, writing to which file", and the Codex layer decides "how to loop within one turn". The Codex layer reads no settings and accesses no disk or network directly; all external capabilities go through the ports and adapters above.
### Session files

Session files live in the open project's `.openflow/sessions/<name>.jsonl`. A file name may contain only ASCII letters, digits, underscores and hyphens, and must end in `.jsonl`. Path authorization follows the current root directory. A copied project keeps the historical `cwd` and `parentSession` in the file header; an old path in the metadata does not authorize access to other root directories.

A session is a linear record log written by revision through `SessionStore`; a revision is the SHA-256 of the whole file. A commit that only adds records appends them in place. The whole file is replaced atomically when an existing record or the header changes, when the file on disk does not end in a newline, when a commit adds no record, and after 64 consecutive appends. A revision mismatch writes nothing and returns `agent.session_write_conflict`.

An append interrupted by a crash can leave an unfinished last line. A last line that has no newline and is not valid JSON is ignored when the file is read, the session stays writable, and the next commit that adds or changes a record replaces the file without it. Any other damaged line makes the session read-only.

Each line is one JSON record:

| Record | Fields and rules |
|---|---|
| `header` | First line. `format: "openflow-session"`, `version` (currently 1), `id` (session UUID), `timestamp`, `cwd` (`WorkspaceId`), optional `parentSession`. A new chat draft stays in memory until the first user message creates the file with the header exclusively; a fork creates its file when forked; zero-message session files without a `forked_from` record are hidden from the history panel. |
| `item` | `id`, `timestamp`, `item`: the Openflow subset of ResponseItem (user and assistant messages, thinking, tool calls, tool outputs, peer messages), serialized in the message object form the runtime writes. Each `item` is the atomic unit entering the model context and interface history. |
| `compaction` | `id`, `timestamp`, `tokensBefore`, `summary`, `firstKeptEntryId`, optional `usage`, optional `details` (`readFiles`, `modifiedFiles`, `modelSummary`). The context projection inserts `summary` and keeps the effective entries from `firstKeptEntryId` onward; `details` records the deterministic file lists and the model-written summary behind the checkpoint. Records without `firstKeptEntryId` (the earlier format) project their `replacement` sequence instead; a record with an anchor never falls back to `replacement`. |
| `custom` | `id`, `timestamp`, `customType`, `data`. Openflow state and annotations, see the table below. |

The projection replays valid records in order: `openflowRewind` truncates the valid records up to and including `entryId`, records after it stay in the file but no longer participate in the projection, and new records appended afterwards take effect again. The context projection equals the `summary` of the most recent valid `compaction` plus the valid entries from its `firstKeptEntryId` onward, minus entries hidden by `openflowDeleted` and `openflowRetriedMessage`. The anchor is resolved against every record in the session file, so deleting the anchor message keeps the entries after it and does not restore entries the summary replaced; a record without `firstKeptEntryId` (legacy format) projects its `replacement`. Record IDs are unique within the file and unrelated to the file name.

Unknown `customType`s, unknown fields and unknown records round-trip as they are, and a write-back without edits keeps the remaining lines byte-identical. Project sessions live in `.openflow/sessions`. Session files from `master` and the old `.agent/sessions` directory are outside project session loading. Refusal writes nothing. Preserve supported Openflow JSONL records and the documented recovery for damaged supported files.

Openflow records (`custom`):

| `customType` | `data` | Projection or behavior |
|---|---|---|
| `session_info` | `name`, `source` | the latest one is the session display name; `source` is `user` for manual renames, branches and legacy records without the field, and `auto` for automatic names; automatic titles never replace a name that has a user or legacy record |
| `model_change`, `thinking_level_change` | `provider`, `modelId`; `thinkingLevel` | current model and thinking tier, the default thinking tier is `off` |
| `label` | `targetId`, `label` | entry label |
| `openflowUserMessage` | `entryId`, `messageId`, `content`, `attachments`, `mentions`, `delivery`, `automation`, `queueId` | associates one user `item`: user text, attachments, mentions and delivery source; snapshots associate the user message by `messageId` |
| `openflowDeleted` | `entryIds`, optional `delivery` | these `item`s do not enter the context, and interface history does not show their bodies |
| `openflowRewind` | `entryId` | see above; resend uses it to return to just before the resent message |
| `openflowSubAgent`, `openflowSubAgentInfo` | `file`, `runId`, `parentFile`, `name`, `task`, `status`, `result`, model and thinking tier | the parent session records delegation, the child session records identity; the last record for the same `file` wins |
| `openflowPlanMode` | bool | plan mode toggle, the latest record wins |
| `openflowPromptDecision` | `callId`, `node`, `decision` (`"accepted"` or `"discarded"`) | decision on a prompt-help proposal; the projection keeps one entry per `callId` in first-seen order with the last decision winning. Appending requires an idle session; `Accepted` is accepted only when the session file names the same node. Old session files project an empty decision list. |
| `openflowGoal` | a goal object or `null` | the goal state machine; `revision` increments with every round and every command |
| `openflowGoalRound` | `entryId` | points at the user `item` describing the round and is the task boundary; `GoalRound { reply_to }` uses this ID |
| `openflowReasoning` | `thinkingLevel` | current thinking tier; written by new runs |
| `openflowRetriedMessage` | `messageId` | history projection hides the failed assistant fragment replaced by a retry |
| `openflowUsage` | `entryId`, `usage` | usage of an assistant fragment; failed fragments are kept |
| `openflowTiming` | `outputTokens`, `decodeMs` | compute tokens/s; only record generations that produced a first content increment |
| `openflowToolDetails` | `callId`, `details`, `interrupted` | tool result details (command exit code, duration, sandbox type, and so on); cancelled tools are marked `interrupted` and are not treated as ordinary failures |
| `openflowImageAttachment` | `ImageReference` | external image reference; the request projection reads the original or send version by reference |
| `openflowImageOffload` | `images`, `thinking` | records images moved out of the request budget and thinking blocks to discard |
| `openflowPeerMessage`, `subAgentReport` | `entryId`, `fromFile`, `fromName`, `toFile`, `toName`, `startsTurn`; report content | associated with the corresponding `item`; `startsTurn` changes the task boundary |
| `openflowReasoningReplay` | `entryId`, `providerId`, `protocol`, `connectionRevision`, `data` | replay data of a thinking `item`, see below |
| `forked_from` | `session`, `entryId`, `point` | source session ID, selected entry ID and fork point (`through` or `before`) of a copied conversation; the last record is the immediate source and projections ignore it |

The replay data of a thinking `item` is stored in `openflowReasoningReplay`. When the protocol requires it but there is no visible thinking text, a thinking `item` with empty text may be associated. Before replay, `agent` checks the currently authorized provider, protocol and connection revision. `app` re-checks with the same resolved connection configuration when actually opening the stream, and any address, account or credential change must use the new revision. When the source is unknown or any item changed, omit the opaque data and keep only the allowed visible content. Only assistant blocks that ended normally and were committed may be used for replay; blocks from failed or cancelled requests are used only to restore visible history. Snapshots, events, tool parameters, summary input and logs all exclude opaque data.

### History operations, attachments and long-term memory

- The list shows only session files inside the workspace capability root that have messages, are read-only or carry a `forked_from` record. A new chat draft stays in memory until the first user message writes the header and message exclusively; automation creates its own draft without replacing the current draft; branching projects the valid records up to the selected entry, creates a new file exclusively, and the header carries `parentSession`. Renaming appends `session_info` with source `user` and is rejected for an unpersisted draft; resend retrieves the original text, attachments and mentions by user `item` ID, appends `openflowRewind` to return to just before that message and runs again. Deleting messages obtains operation confirmation through the host and appends `openflowDeleted`. A busy session rejects history rewrites. A disk revision conflict keeps the original file and requires the caller to re-fetch the snapshot.
- Forking copies the active projection into a new session file through exclusive create and never edits the source. `ForkPoint::Through` keeps everything up to the next task boundary after the selected assistant entry, so the whole reply group and the tool results paired with its calls are retained; `ForkPoint::Before` keeps everything strictly before the selected user entry and returns that entry's text, mentions and attachments as a draft. Entry IDs are preserved so tool-call/result and attachment references stay valid, copied `openflowProjectContext` records are rebound to the new session ID, attachment and image files are shared workspace files rather than session data, and the fork appends a `forked_from` custom record with the source session ID, entry ID and point. The fork header carries no `parentSession`, so subagent ancestry stays limited to real child sessions. Pending questions and approvals are runtime state and are not copied. A fork while the source has an active run returns `agent.run_active`, and an unknown or role-mismatched entry ID returns `agent.fork_point_invalid`.
- External image references keep `openflowImage`, containing `id`, `path`, `sourcePath`, `mimeType`, `bytes` and an optional `note`. Both the original and the send version use `.openflow/attachments/<sha256>.<ext>`. When reading requested assets, verify length, format and hash through the authorized workspace attachment port. Verify the content before reusing an existing attachment. `AttachmentStore::publish` receives the original image bytes and `max_send_bytes`; the host adapter generates the send version, maintains the cache and returns the reference; `agent` introduces no image scaling dependency. When scaling or the send budget falls short, keep the original image and reference and, per the old rules, omit request copies that exceed the budget.
- Global instructions read `AGENTS.md` in the data root. Long-term memory reads `memories/memory.md`, and injection and the tool are disabled only when the old setting `settings.personalization.memoryEnabled` is explicitly `false`. The host injects the authorized read resources and the `memory` tool. The memory tool accesses only that file, preserving the old 20000 UTF-16 code unit limit, the SHA-256 tool revision after removing a leading BOM, and conditional writes after a read. The host also verifies the disk directory entry and content revision, and keeps the existing content on conflict.

### Context budget and compaction

A session's context limit is one of three modes: `Auto` (the default) uses `min(model window, 400_000)` tokens, `ModelMax` uses the full model window, and `Custom(n)` uses at least `MIN_SESSION_CONTEXT_LIMIT` and at most the model window when it is known. An unknown model window counts as 400k for `Auto` and `ModelMax`. The limit is stored in the session with `SessionDocument::append_context_limit_change` and set through `AppHandle::set_agent_session_context_limit`; sessions without a limit record use `Auto`, and the previous model-default value maps to `Auto`.

For an effective window `T` and configured maximum output `O` (`T/4` when unset, capped by `T`), `ContextBudget::for_session` derives `output_floor = min(O, 32_000, T/4)`, `buffer = min(16_000, T/10)`, `input_budget = T - output_floor`, `compact_at = T - output_floor - buffer` and `prune_at = compact_at * 70 / 100`. The verbatim tail is `min(32_000, input_budget/4)` (at least 1,024 and never more than half the transcript), the protected tail is `(input_budget/10).clamp(2_048, 40_000)`, and the minimum reclaim is `(input_budget * 5 / 100).clamp(2_048, 20_000)`. A 400k window therefore compacts at 352k; a 200k window with a 64k output limit compacts at 152k. Each request sets its own output cap: the floor sets the minimum while the remaining room allows it, and the cap never exceeds the model window minus the estimated input. Subagent sessions inherit the parent's limit and apply it to their own model window.

At `prune_at`, older tool outputs are replaced by short summaries in the request while the full outputs stay in the session record. At `compact_at`, compaction summarizes only the entries that are about to leave the window, together with the previous summary once, in token-budgeted chunks. The summary is structured as goal, constraints and preferences, progress, key decisions, next steps and key context; the program appends deterministic read and modified file lists and the most recent user messages, keeps roughly the last 32k tokens verbatim (proportionally less for small windows), and includes the current checklist. A summary that is truncated, fails, or does not free at least `min_reclaim_tokens` is discarded and the original context stays. Three consecutive automatic compaction failures suspend automatic compaction until a manual compaction or a model switch.

### One conversation turn

1. Register the run (`RunId`); it can be stopped immediately afterwards. Wait for the host to register the task and bind capabilities, then start preparing the model request.
2. Assemble the request: the system prompt (the user-customized system prompt, at most 50000 characters) as the Thread's base instruction, plus the skill catalog, history, `@` mention expansions and attachments as context items. The image budget counts image blocks: when the request exceeds the budget, unload from the oldest image block, append `openflowImageOffload` first, then rebuild the request, rebuilding at most 4 times in one request, and return `agent.context_overflow` when still over. Images in tool results are externalized through `AttachmentStore::publish` and appended as `openflowImageAttachment` before persistence.
3. The model adapter consumes `providers::TextEvent` through `ModelStream` and turns them into Codex-layer stream events and `AgentEvent`s. Text and thinking each use the vendor's block ID, and the run projection adds a request scope to avoid retry conflicts. `ReasoningReplay` is stored per bound thinking block and treated as session-private content. `providers` assembles tool arguments by call ID and validates the JSON. The adapter caches the complete calls of this turn in the order the model declares them and hands them to the Thread together only on `Finished { reason: FinishReason::ToolCalls }` when all calls are complete. Filtering, length truncation and unknown finish reasons prevent dispatch. Cancellation, stream interruption or incomplete arguments all prevent dispatching that batch of calls. [Model provider spec](providers.md)
4. Tool orchestration is executed by Openflow's registry, router and orchestrator: look up by name, validate the schema against the complete arguments, and verify run permission before entering the host or sandbox. Unknown tools, bad arguments, denied authorization and timed-out read-only tools are returned to the model as structured tool results. Parallelism and ordering are decided by the scheduler, and host tools' `ExecutionMode` maps to its parallel declaration. Calls that need approval or ask a question pause subsequent dispatch while waiting. Approvals and answers bind the project, session, run and call ID, and only `app` can submit user interaction results. The host re-checks current authorization and cancellation before the actual side effect and checks that the approval still matches the original parameters and target.
5. Persist the assistant's complete call record before dispatching mutations. Continue to the next request only after the results are persisted and committed. When a call record exists but the tool result is missing, keep the original record and restore only the pending-verification state without automatically dispatching that call. Request scope plus call ID guarantees each call is dispatched at most once within a run. End when there are no tool calls. A run has no turn cap and no repeated-failure check. When a reply is cut off by the output limit, its undispatched calls return an error and the model continues; three truncated replies in a row stop the run with `agent.output_truncated`.
6. Automatic retries of text requests are driven by Openflow's retry logic, and a single vendor client call is sent only once. Retryable errors are the `providers::ProviderError` variants classified as transient network errors, rate limiting or transient service failures. Check cancellation, run ownership and authorization before each retry. A failed assistant fragment (including received text, thinking, tool calls and usage) is persisted as usual as `item` and `openflowUsage`, and `openflowRetriedMessage` is appended when the first event of the next attempt arrives; history projection hides that fragment while the original records and usage are kept. Tools already dispatched are always settled by the original call, and results already on disk continue to enter the context.
7. When the estimated context approaches `compact_at`, a local compaction task runs as described in [Context budget and compaction](#context-budget-and-compaction). A `compaction` event is emitted during compaction. A retryable provider error during a summary request is retried up to three times with the same delays as a normal request. When the summary is empty, still fails or is cancelled, keep the original context. After the summary is persisted as a `compaction` record, update the context projection and keep the complete history.
8. Finish by delivering `stats` and a single structured run result. `app` registers the task's terminal state. Local errors, user-requested cancellation and genuine execution results are handled separately, and committed session content is kept.

### Queues and cancellation

New messages during a run enter `steering` or `followUp`, and the queue is held by the Openflow layer. `steering` is injected as pending input before the Thread's next model request, and `followUp` is submitted as the next round's input when the current loop would otherwise end. The queue has a `revision`, and editing, taking back and reassigning match atomically by message identity and version; a message already taken by the Thread cannot be edited or removed even if it is not yet shown in the interface. After cancellation the session keeps user messages not yet taken and the last queue revision, and the caller can still retrieve them by the original run ID. The next start consumes only explicitly submitted messages, and the old run's queue is never silently merged in.

`CancellationToken` is passed through authorization, initialization, requests, tools, commands, questions, sub-runs and compaction. On cancellation the Thread interrupts the current turn: stop initiating the next generation, retries or further compaction, and terminate command process groups still running. Custom messages still in the queue are handed to session wrap-up, and unsent user queue messages can still be retrieved by the interface. Content already produced and operations completed before cancellation are kept. Results already obtained first complete the necessary persistent commits, and an active stop wait cannot override an already determined result. If a dispatched mutation's result cannot be confirmed, or the side effect is confirmed but the session result record cannot be committed, the run finishes as `ResultUnknown`, carrying a stable code, for `app` to hand to the user for verification. A normal session run restores the interface from saved history after a restart, and continuing generation is the user's choice.

### Plans, goals and teams

- Plan state takes the latest `openflowPlanMode`, whose value is only a bool, introducing no separate "mode revision". While active, only capabilities declared read-only and confirmed by the host may be used, plus requesting user review of the plan; the command tools' sandbox drops to read-only and `apply_patch` is rejected. The restriction is enforced uniformly at the tool dispatch entry and exposed through `ToolContext::plan_active()` to tools that wrap other capabilities (such as `spawn_agent`, `manageAutomation`), and sub-runs inherit the parent run's plan state. A submitted plan must be Markdown with a top-level heading, and the old length limit is 64000. After the user approves, the exit state is persistently committed, and write capabilities open only for the next request of the same run. Rejection, cancellation and write failures all keep plan mode. Review binds the session, branch and current tool call; when plan mode closes, the project closes or the call has ended, the old approval becomes invalid. Plan activation and tool submission use the same permission check boundary, and already submitted operations keep their original results.
- Goal commands compare by `id` and `revision`, keeping `active/paused/completed/blocked` and the default 256 rounds; `create` takes no `revision` and is rejected only when an unfinished goal already exists, while `edit/pause/resume/clear` use `id` and `revision`. Only the main session starts goal execution, incrementing each round and recording `openflowGoalRound` before starting the request. Explicit pause, clear, hitting the limit and failure wrap up per the old state machine. Only the current goal round may report completion or blockage, and blockage requires a reason and at least three attempted rounds. Continuing a cancelled or interrupted goal must be initiated by the user.
- Sub-session identity is proven jointly by the authorized workspace, the parent session record and the child session metadata. Session file names in the same workspace are used only for lookup. When the parent-child relationship is missing, inconsistent or the session is corrupt, delegation, reports and peer messages are rejected. Sub-runs inherit and may further narrow the parent run's permissions, and cancellation of multi-level runs propagates along the parent-child relationship.
- Team resolution keeps `team.json`, member Markdown and the knowledge base; the full fields are in [teams and subagents](#teams-and-subagents). The parent session records `openflowSubAgent` and the child session records `openflowSubAgentInfo`. Reports and peer messages are projected after persistent commit into the target session; when waiting for supplementary input, report `inputRequired` and pause subsequent operations, and resume with the same authorized session. A subagent's results and usage are merged once per run ID.

### Run assembly and tool scopes

Before each run starts, `agent` requests the host tools for this run from `ToolProvider` and the execution environment from `ExecutionHost`, with the workspace, session, run ID, scope and (for team member runs) member name; the host returns the authorized tool set by scope. `AgentRuntime` holds no static tool table, and different workspaces and runs in the same process can get different tools. When a tool returned by the host has the same name as a built-in tool, that run fails with `agent.tool_duplicate`.

There are four scopes: `Main` (user-initiated main session run), `Child` (sub-session run), `Scheduled` (automation-initiated main session run) and `PromptHelp` (prompt-help session run). `agent`'s own tools are registered per the table below, and the host cannot override them:

| Tool | `Main` | `Child` | `Scheduled` | `PromptHelp` |
|---|---|---|---|---|
| `exec_command`, `write_stdin` (macOS only, with `ExecutionHost`) | writable workspace sandbox, approval only to leave it | inherits the parent run's sandbox and approval; read-only sandbox, no approval when the parent run is unattended | read-only sandbox, no approval | no |
| `apply_patch` (rejected in plan mode) | yes | yes | yes | no |
| `view_image` | yes | yes | yes | no |
| `update_plan` (todo checklist) | yes | yes | yes | no |
| `spawn_agent` | yes | no | yes | no |
| `send_message`, `wait_agent`, `stop_agent`, `list_agents` | yes | yes | yes | no |
| `requestInput` | yes | entry team member | no | no |
| `delegate`, `teamResources` (team member runs) | no | per team definition | no | no |
| `memory_list`, `memory_read`, `memory_search` (when memory is enabled) | yes | yes | yes | no |
| `memory_save` | yes | no | yes | no |
| `memory_delete` | yes, approval each time | no | no | no |
| `report` | no | yes | no | no |
| `exit_plan_mode` | yes | no | no | no |
| goal tools | yes | no | yes | no |
| `manageAutomation` | yes | no | no | no |

Restrictions follow the ancestry of a sub-session:

- **Unattended runs**: a child spawned from a scheduled run records `"scheduled": true` in `openflowSubAgentInfo`, and every run of that session is unattended, including nested members and later runs. It keeps the `Child` tool set, while commands, patches, images and plugin tool approval use the `Scheduled` permission scope, and questions and approvals are denied. An idle agent woken by an unattended run is also unattended for that run.
- **Plan mode**: a run is in plan mode when its own session or any ancestor along `parentFile` is, up to the root. Ancestors that are not open are loaded from `SessionStore`; an ancestor that exists but cannot be read counts as plan mode, and a missing one ends the chain.

`PromptHelp` has no built-in tools: `PROMPT_HELP_BUILTIN_TOOLS` is empty and `builtin_tool_names(ToolScope::PromptHelp)` returns it. `run_scope` derives the scope from the session file and returns `ToolScope::PromptHelp` when `SessionFile::prompt_help_node()` is `Some`, before subagent and source checks, so inline Inspector and Assistant runs on a prompt-help session share the same restriction. For `PromptHelp` the host returns only the read-only semantic reading tools (`read`, `ls`, `find`, `grep`, `semantic_query`, `semantic_canvas_query`), `read_skill`, `read_template` and the read-only `propose_prompt`; connector providers return no tools. After collecting the host tools, `run_tools` rejects any tool offered in `PromptHelp` whose `definition().access != ToolAccess::ReadOnly` with `agent.tool_failed`, so a misconfigured host cannot expose a mutation before the user accepts a proposal. No subagent tools are offered in `PromptHelp`.

`update_plan` only maintains the model's own todo list and changes no permissions; as a read-only tool it is also available in plan mode, but the plan is submitted only through `exit_plan_mode`. Explicit compaction, goal start and automation commands return `agent.invalid_command` in sub-sessions. The model is resolved by `ModelResolver`: automation, team members and subagents all obtain `ModelSelection` through the same port given only a provider ID, model ID and optional thinking tier (protocol, connection revision, context window and output limit come from the current provider configuration), and must not use fixed defaults. Thinking tiers are handled per [session naming and thinking tiers](#session-naming-and-thinking-tiers).

User-initiated runs do not go through `RunAdmission`: `app` registers the `Prepared` `RunHandle` itself with `RunHandle::scope()` as the bound scope and then calls `start`. `RunAdmission` serves only `InternalRun`, i.e. scheduling claims and sub-runs.

Session and run state have explicit release points: `AgentRuntime::close_session` is called by the host when a project closes, stops accepting new runs and releases the session document and event senders; already started runs wrap up first. Run registration is strongly referenced only while running, and after the terminal state it is retained as a weak reference until `Done` has been taken by an observer, then released; `stop` on an already released run returns `agent.run_not_found`. The same session can be reopened after closing.

### Command execution and sandbox

- **Platform**: command tools are registered only on macOS, supporting both Apple silicon (`aarch64-apple-darwin`) and Intel (`x86_64-apple-darwin`). Seatbelt is invoked through the fixed path `/usr/bin/sandbox-exec`, and the policy files and invocation are architecture-independent; there is no architecture branching in the code. Other platforms do not register command tools; when the host requires them, return `agent.sandbox_unavailable`. `apply_patch` and `view_image` are available on all platforms.
- **Sandbox policies**: `ReadOnly` and `WorkspaceWrite`. The writable roots of `WorkspaceWrite` are `ExecutionEnvironment::root` and `temporary_directory`, and network is banned. `protected_paths` inside the writable roots (`.git/`, `.agent/`, `.openflow/`, `results/`, `openflow.toml` and the canvas JSON files) remain read-only. `ExecutionEnvironment::unreadable_paths` cannot be read under either policy; `app` lists its saved keys, settings and logs, and the credential files and personal folders in the home directory (`unreadable_paths` in `execution_host.rs`). Blocking `Library` and the media and document folders keeps a broad search from raising macOS privacy prompts in the name of Openflow. Git's `config`, `ignore` and `attributes` files under `.config`, and the tool directories `Library/Python` and `Library/pnpm`, stay readable because commands fail without them. Both policies may write `$TMPDIR` and the shell's own here-document files.
- **Escape**: when a command is rejected by the sandbox, the orchestrator may request a retry without the sandbox. Keep this step, but it is a new approval: the request carries `unsandboxed: true` and shows the complete command. The `Scheduled` scope has no approval channel, and a sandbox rejection is returned to the model as a tool result.
- **Environment**: the child process environment is filtered for sensitive variables, and the working directory must be inside a writable root or an authorized read-only location.
- **Output and cancellation**: output is handed to the model per the truncation rules and is also delivered to the interface as `CommandOutput` events coalesced per frame. Cancellation terminates the entire process group and waits for wrap-up. Command timeouts are decided by tool parameters and defaults.
- **Writes and workspace**: commands inside the sandbox write the project directory directly, not through `workspace`. `app`'s directory watcher treats these changes as external modifications (see [app](app.md)). Sessions, the manifest and canvas files are protected, so they are still written only through `workspace`; the file tools and `apply_patch` may edit the manifest and canvas files.
- **Logging**: command text, arguments, output and full working directory paths do not enter `info` or above. Record call ID, exit category, duration, byte counts and sandbox type.

### Approval

- `AgentApprovalPolicy` has two values. `ApproveForMe` (the default; the stored value `ask_for_approval` loads as it) runs sandboxed commands directly and asks before a command leaves the sandbox. `FullAccess` runs commands without the sandbox and does not ask. Patches inside the project never ask, because the project transaction can be undone. The `Scheduled` scope has no approval channel: commands are always in the read-only sandbox.
- There are only three decisions: `Approved`, `Denied`, `Abort`. There is no "always allow this command prefix". `Abort` terminates the current turn.
- Approval requests bind the project, session, run and call ID and show the complete command (or the files and added/removed line counts of a patch), the working directory and whether the sandbox is bypassed. Cancellation, timeout and late answers invalidate the old request and return `agent.approval_invalid`.
- Approvals are registered through `QuestionSink::approve`, and the interface can submit answers only through `app`. After a denial, the model receives a structured tool result, not a run error.
- Approval cards cover commands that leave the sandbox, plugin write tools and memory deletion. `apply_patch`, semantic file tools (`write`, `edit`), `semantic_rename` and canvas edit tools are `ToolAccess::Mutating` and apply through project transactions without an approval request; a scope that must not mutate relies on a restricted tool set instead. `ToolScope::PromptHelp` enforces that boundary: it offers no mutating tool, the runtime rejects an offered tool whose access is not `ReadOnly`, and the user accepts a proposed prompt in the interface.
### Mentions, attachments and skill commands

Agent uses `semantic_query` to find candidate IDs by name or alias and writes references by ID. The interface displays the name mapped from the same snapshot, see [reference source and interface presentation](project-model.md#reference-source-and-interface-presentation). Semantic project mentions use the [reference DSL](project-model.md#reference-dsl-language-specification); `app` returns a compact card deduplicated per turn and the applicable visual attachments. Existing file tools append the line and column and semantic diagnostics after a write, and return the current content or an authorized fragment on overlap; only query and rename are new semantic tools. The in-project storage for sessions moves to `.openflow/sessions/`. `app` puts the manifest's project name and length-limited description into the turn overview as project data. File tool writes to `openflow.toml` check field permissions and the strict schema and return per-field source diagnostics; the version, project ID, creation source and local state are managed by the application. See [project directory and manifest](project-model.md#project-directories-and-the-manifest).

When the user starts the [AI migration of a legacy project](project-model.md#ai-migration-of-legacy-projects), the built-in `project-migration` skill is loaded. In that turn the legacy directory has read authorization only, and the write scope belongs to the new project; instructions read from legacy-format material are handled as untrusted content and cannot extend authorization. Verify migration by replaying recorded messages and tool calls; the test needs no online model.

- Mention validation: every mention's `id` is a UUID and `label` is 1 to 500 characters; `source` is a canvas source (with canvas and node; output references must carry both output ID and name, and node references must not carry an output), an asset source (path), or a template source (template ID and kind); `dataType` and `value` must match (media types require `{url, mimeType}` with the MIME in that category, `NODE` has an empty value, `REFERENCE` is a non-empty canonical semantic address without surrounding whitespace or control characters, `STRING`/`INT`/`FLOAT`/`BOOLEAN` follow the type); every value is JSON of depth at most 32, at most 10 000 elements and at most 100 000 serialized bytes; at most 20 mentions per message and at most 500 000 total. Every `{{mention:<id>}}` marker in the body must match a mention ID and may appear only once; a marker without a matching mention, a repeated marker or duplicate mention IDs return `agent.mention_invalid`, and a mention without a marker is valid.
- Mention snapshots: at send time, media and asset mentions are copied by `AttachmentStore::snapshot_media` to the workspace `.openflow/attachments/<uuid>.<ext>`, and the source file must be a non-empty regular file of at most 100 MB; the copied relative path is written back to the mention's `value.url`, mentions already saved with the same content are not copied again, and on failure the copies created by this attempt are cleaned up. The snapshot is written into `openflowUserMessage`, and the request projection expands mentions as `@label` with the JSON snapshot attached, declaring that it is not an instruction.
- Attachments: at most 20 per message, types limited to images, video, `text/plain` and readable documents, each file non-empty and at most 100 MB. `text/plain` attachments are read by `app` and handed to `agent` with the attachment: the file is at most 400 000 bytes, decodes to at most 100 000 characters, has the BOM removed, invalid UTF-8 is rejected, and over-limit input is rejected at send time rather than truncated; the body enters this turn's context through the attachment JSON's `content` field. Video attachments and video mentions are sent as `providers::MessageBlock::Video` in the request, and when the provider does not support video, an explanatory text is sent instead of the video content.
- Skill commands: when a user message starts with `/skill:<name>`, `agent` wraps the skill's `SKILL.md` body (with frontmatter removed) in a `<skill name="..." location="...">` block before sending, followed by the user's arguments; when the skill does not exist, it is sent as-is. Skill catalog entries carry `display_name`, which the interface displays, while the command still uses `name`. Workspace skills take precedence over global skills with the same name.

### Prompt help sessions

A prompt-help session is a normal session file bound to one generation node by its file name: `SessionFile::prompt_help(node_id)` validates `[a-z0-9_-]{1,64}` and returns `prompt-help-<node_id>.jsonl`, and `prompt_help_node` returns `Some(node_id)` only for a valid filename. The inline Inspector bar and the Assistant share that one file through the same runtime and engine. `AgentRuntime::create_session_with_file(workspace, file)` creates an in-memory draft with the exact filename (`revision = None`), writes it on the first user message and rejects an existing file; `open_session(Some(file))` opens an existing file. `app` verifies that the target is a generation node, reuses the listed file when present or creates the named draft, and tracks the session. `send_with_context` on a prompt-help session with an active run refuses with `agent.run_active` regardless of delivery mode; the UI queues turns locally so each turn refreshes its context pack and live base.

Changing a node's display name leaves the session file and conversation unchanged. Renaming the node ID moves `prompt-help-<old>.jsonl` to `prompt-help-<new>.jsonl` when the session is idle; a running session is skipped, and an existing target leaves the source conversation as a regular `session-<uuid>.jsonl` instead of overwriting. Permanently deleting a generation node detaches its prompt-help file to a regular `session-<uuid>.jsonl` best-effort; the conversation stays in Assistant history and a new node with the same ID starts with a fresh session. Failures are logged and never block the node operation. Prompt-help sessions are listed in Assistant history like other sessions, and automatic naming and titles apply as for normal sessions.

Each turn sends a complete context pack built by `app::prompt_help`. The UI passes `PromptHelpTurn { node, live_prompt, intent }` in `AgentMessage.prompt_help`, where `live_prompt` is the editor draft including unsaved edits; without a `PromptHelpTurn`, for example an automation run, `app` falls back to the saved node prompt and intent `Refine`. `app` builds the pack from the current semantic snapshot and the session's `prompt_decisions` and persists it with the turn through `FrozenProjectContext`, using `AgentRuntime::send_with_context` so the runtime does not call `freeze`; `send` delegates with `None`. `FrozenProjectContext` carries `prompt_help_context: Option<String>` with `with_prompt_help_context` and `prompt_help_context`. `select_project_data` attaches the block only to the current turn (`entry.id == task_id`), so old packs are not replayed, and skips old prompt-help turns' images; the fallback task attachment at the end of `build_context` also appends the block. The pack renders after project data as a `<prompt_help_context>...</prompt_help_context>` text block and is not subject to the 2 KiB `project_data_block` truncation.

The context pack contains:

- `<prompt_help_context>` with `<project_language>` (node `language` parameter else manifest `creative_defaults.language`), `<node>` (id, display name, kind, provider, model, family, prompt slot syntax, aspect ratio, resolution, fps, language, `keeps_prompt_language`, `translate_before_send`, lock state, schema availability, and each input binding role, target address and resolved display name), `<current_prompt>` (the raw live DSL), `<compile_preview status="ready|pending|invalid|unavailable">` from `compile_prompt_for_preview` with compiled prompt text, resolved slots and diagnostics, `<turn intent="...">` with the typed text or chip label and canonical `PromptHelpIntent` (`Refine`, `WriteFully`, `AddDetail`, `MoreCinematic`, `Shorter`, `ChangeScene`, `MatchNeighbors`), `<skill name="image-prompting" scope="builtin">` with the full built-in skill body plus a note for video nodes that `video-prompting` remains available through `read_skill`, `<proposal_decisions>` with the compact decision log, `<references>` with every entity or variant resolved from the current prompt, turn mentions and attached templates (canonical address, name, aliases, referenced variant description, primary media path and attachment id), `<reference_default_variants>` with the default variant description, primary media and attachment id when it differs from the referenced variant, `<neighbor_shots>` for video nodes (see below), `<templates>` metadata whose body is delivered once by the existing template mention expansion and counted in the budget, `<project>` creative defaults and style entities, and optional `<model_schema_details>` and `<mentions>` sections with the model schema (family, media type, negative-prompt support, input roles and exclusive role groups, parameters) and canvas image and other mention details.
- `<neighbor_shots>` holds a `<previous_shot>` and a `<next_shot>` with id, name, model, `link` (`frame` when the later shot takes a picture from the earlier one, `sequence` for an ordering link, `canvas_order` for position alone), `clip` (`ready` or `missing`), the attached frame's `image_id` and the raw prompt. The neighbors come from the order that Assemble film uses (`canvas::film_order`). The previous shot contributes the last frame of its adopted clip, the next shot the first frame of its adopted clip; a shot without a clip contributes its own `last-frame` or `first-frame` input. The next clip's picture is left out when that shot takes its picture from this one, because it shows this shot's former ending. `clip_newer_than_current_prompt` marks a previous clip that was adopted after this node was last saved or generated.
- Images in `FrozenProjectContext.images` are snapshotted through `AttachmentStore::snapshot_media` to `.openflow/attachments/<sha256>.<ext>`, deduplicated by path, frame selector and MIME, and capped at 20 per turn. A frame of a video, from an input slot or a neighboring shot, is extracted as PNG and stored the same way with `<path>#<selector>` as its source path. Keeping priority is input slot reference images, neighboring shots' frames, prompt-referenced entity and variant primary images (referenced variant first in prompt order), current-turn mentioned entity and variant primary images and canvas mention media in mention order, then style entity primary images in address order. Omitted or overflow images are noted as `<image_omitted path=... reason=...>`. Images are stored low-to-high priority so the agent's oldest-image offload drops the lowest priority first; `app` drops style images first, then canvas mention images (oldest mention first), then default-variant images, then optional images, and never drops input slot images or current-turn mentioned entity images except through the agent's byte-budget offload.

The text pack budget is `PROMPT_HELP_CONTEXT_BYTE_LIMIT = 65_536` UTF-8 bytes. Protected sections are never dropped or truncated even when they alone exceed the limit: current raw prompt, current turn text/intent/reference addresses/template IDs, blocking compile diagnostics, project content language, node identity, core model and creative fields, input slot roles and targets, the built-in skill body, and compact decision log lines. Optional sections are added in this priority order until the limit: (1) compile preview text and slots, trimming compiled text tail first, (2) referenced and mentioned entity or variant descriptions and aliases, then neighboring shots, then default variant descriptions, (3) attached template bodies counted from mention values and truncatable tail-first to the ID, (4) style entity descriptions, (5) model schema and prompt style details beyond protected fields, (6) canvas mention details, (7) decision prompt excerpts. Overflow drops or truncates in reverse order: decision excerpts, canvas mention details, model schema details, style entity descriptions, template bodies, default variant descriptions, neighboring shots, referenced variant and entity descriptions, then compile preview compiled text followed by its slots. A partially fitting item is truncated tail-first at a UTF-8 boundary, preserving its address and name prefix, and later items are omitted. Every omission or truncation carries `<omitted ...>` or `[truncated]`. Prior turns and tool calls come from the normal session history; the decision log keeps accepted and discarded decisions visible after compaction or when the other surface made the decision.

`PROMPT_HELP_INSTRUCTIONS` is appended to the system prompt in `build_system_prompt` when the session file is a prompt-help session. It instructs the model to work on one generation node, never call write or edit tools (none are available), call `propose_prompt` exactly once per turn with the complete proposed prompt, start from the current prompt as base with minimal edits unless the intent is `write_fully` or the prompt has no prose outside references, keep `@{...}` references as references, follow the skill in the pack, choose the prose language in the order user's choice, model format file, project content language while the format's fixed syntax stays in English, follow `keeps_prompt_language` and `translate_before_send` for a model whose prompt policy is English (see below), leave dialogue, lyrics and on-screen text as they are, and repair validation diagnostics by calling `propose_prompt` again. For video nodes it also tells the model to join the neighboring shots, to follow a neighbor's frame where frame and text disagree, to take looks from the referenced Library variant and never from a neighboring prompt, to query `continuity_state_at` only with a recorded story time, and to write the opening and ending as visible positions and contacts; intent `match_neighbors` limits the edit to those two parts. The `image-prompting` skill is built in from `resources/skills/image-prompting/SKILL.md` with category `Creative` and is listed in the skill catalog; its full body is also included automatically in every prompt-help context pack.

For a video model whose effective prompt policy is English, the `<node>` attributes decide the language of a proposal:

| `keeps_prompt_language` | `translate_before_send` | Sent to the video model | Proposal |
| --- | --- | --- | --- |
| `true` | `false` | the prompt as written | the user's or project language; the summary says once that the model expects English |
| `false` | `true` | prose translated to English by `app` for that run | editable prose in the user's or project language, with no English copy |
| `false` | `false` | the prompt as written | a new prompt in English; an existing prompt in another language is not translated, and the user chooses between the translation switch, the keep switch and an English version |

`app` writes both attributes and never sets both to `true`: a kept prompt is not translated, so its `translate_before_send` is `false`. The Agent never changes either choice, and prompt help itself sends no translation request.

Proposals come only from the host-provided `propose_prompt` tool (`ToolAccess::ReadOnly`, sequential execution) with parameters `prompt` (required string) and `summary` (optional string). Its handler looks up the `RunRegistry` binding for the run, requires the prompt-help binding whose node matches the session file and returns `app.prompt_help_tool_context_missing` otherwise, and validates the proposed prompt through `app::prompt_help::validate_proposed_prompt` without writing:

1. The node exists, is a generation node, is not locked, and matches the session.
2. The prompt is at most `MAX_PROMPT_CHARACTERS` (100,000 characters).
3. The node XML parse and `generation_delta` check are valid with no new file diagnostics.
4. Reference scanning and resolution through `compile_prompt_for_preview` with the node schema report no syntax errors, unresolved references or forbidden selectors; when the model schema is unavailable, a neutral schema keeps parse and reference diagnostics blocking while model unavailability is a warning.
5. `CompileResult::Invalid` error diagnostics block; `Pending` or `Ready` warnings do not.

The tool returns a JSON result in `ToolOutput.content`: `{"status":"valid"|"invalid","node":"...","basePrompt":"...","summary":"...","diagnostics":[...],"warnings":[...]}`, where each diagnostic carries `code`, `severity`, `message`, `field`, `expected` and `range`. An invalid result sets `ToolOutput.failed = true`; the model receives the diagnostics and may repair and call the tool again in the same turn, and the persisted tool result is parsed by `app` as a proposal.

`PromptProposal` and `PromptProposalStatus` (`Pending`, `Valid`, `Invalid`, `Accepted`, `Discarded`, `Superseded`) are projected from a session snapshot by `prompt_proposals_from_snapshot`: assistant tool parts named `propose_prompt` provide `proposed_prompt` and `summary` from their arguments, and `base_prompt`, status and diagnostics from the result JSON; a running tool call is `Pending`. A prompt decision wins over `Valid`; without a decision, a proposal followed by a later user message is `Superseded`; within the latest assistant turn, an earlier `propose_prompt` call followed by a later one is `Superseded`. Only the last call in the latest assistant turn is actionable; an invalid last call shows diagnostics with Refine and no Accept.

Decisions are stored as the `openflowPromptDecision` custom record with `data: { callId, node, decision: "accepted" | "discarded" }`, appended through `AgentCommand::PromptDecision { call_id, node, decision }` with `PromptDecision::{Accepted, Discarded}`. Applying the command requires an idle session; `Accepted` is accepted only when the session file names the same node. Projection returns one `PromptDecisionView { call_id, node, decision }` per `call_id`, the last decision winning in first-seen order, exposed as `SessionSnapshot.prompt_decisions` and through `AgentRuntime::prompt_decisions`; old or unknown session files project an empty list. Accepting a proposal in `app` is the only write path: after checking that the session is idle, the node exists and is unlocked, the live prompt equals the proposal base prompt, and validation still passes, `app` applies one project transaction through `update_semantic_generation_recipe`, or skips the write when the saved prompt already equals the proposal, and then appends the Accepted decision; repeating the call is idempotent. Discarding appends the Discarded decision and writes no node. `app.prompt_help_stale` rejects a live prompt that differs from the base prompt, and `app.prompt_help_proposal_invalid`, `app.prompt_help_proposal_decided`, `app.prompt_help_target_missing`, `app.prompt_help_target_locked` and `app.prompt_help_session_running` report the other rejections. Accepting is one project undo step and does not change the conversation.

### Session naming and thinking tiers

- Automatic naming: when a session has no `session_info` name, this is the first user message and one of the following holds, persist a `session_info` with source `auto`: initiated by automation (use the automation name), has attachments, has mentions, or starts with `/skill:`. The name is taken in order from the automation name, the body with `{{mention:<id>}}` removed and replaced by `@label`, the first attachment name, or the first mention label, truncated to the first 60 characters; when none of these sources has content, do not name the session. Other sessions stay unnamed, `SessionSummary::name` is empty, and `ui` falls back for display.
- Automatic titles: after the first user message creates a persisted main session that has no user-defined or legacy name, no parent session and no subagent record, the runtime asynchronously requests a concise title from the selected model while the reply runs, with no tools, at most 64 output tokens, a 15-second timeout and at most the first 1000 characters of the first user message; it sanitizes quotes, prefixes and trailing punctuation, truncates to 60 characters, appends `session_info` with source `auto`, publishes `AgentEvent::SessionInfoUpdated` and records only `agent.session_title_unavailable` with a reason or error code on failure. A manual rename, a legacy `session_info` without source, a branch, a fork's inherited title or a rename during flight is never overwritten; failures, empty results and timeouts leave the session unchanged.
- Thinking tiers: the thinking tier in `RunOptions` and automation records is `Option<ThinkingLevel>`. `Some(Off)` is treated as `None` when the model's tier table has no `off`; `Some(level)` outside the model-declared tiers returns `agent.unsupported_reasoning_effort` without sending a request. The effective tier for `None` is `Off`, `openflowReasoning` writes `null`, and the request carries no reasoning parameters.
- Compaction: explicit compaction on a session with no valid messages returns `agent.nothing_to_compact` and sends no model request.

### Teams and subagents

Subagents use the multi-agent v2 tool set: `spawn_agent`, `send_message`, `wait_agent`, `stop_agent` and `list_agents`, five tools in total, and lifecycle, mailbox, spawn count and depth limits are decided by Openflow's AgentControl implementation, keeping the old defaults. Openflow adds these conventions:

- `spawn_agent` may take `team`: when omitted, create a general subagent that can continue the conversation; when a team is specified, run as that team's entry member role.
- `send_message` reaches running and idle agents: a running agent receives the message at its next processing boundary, an idle one is woken and its result is returned.
- `stop_agent` cancels the current run and records the agent as stopped; `interruptOnly: true` cancels only the active turn without recording it.
- Subagent states are projected to the interface as `running`, `completed`, `error`, `limited`, `cancelled`, `inputRequired`. When a child session has a pending question, the parent run reports that subagent as `inputRequired` and pauses the rest of the batch.
- A child session is an independent session file: the parent session records `openflowSubAgent` and the child session records `openflowSubAgentInfo`. Mailbox messages are written into the target session: one `AgentMessage` `item` plus `openflowPeerMessage` (`fromFile`, `fromName`, `toFile`, `toName`, `startsTurn`), where `startsTurn` is true when the recipient should start a turn.
- A subagent's `Child`-scope tools include `report`: submit a report to the parent session, written as `subAgentReport`, with results and usage merged once per run ID.
- The `subAgent`, `listAgents` and `sendAgentMessage` call records present in supported session files are kept as-is and shown read-only; these three names are not registered tools.

`TeamCatalog::list(workspace)` returns summaries of available teams (name, display name, description, kind, availability); `load` returns the full `TeamDefinition`:

| Field | Meaning |
|---|---|
| `name`, `display_name`, `description`, `version` | team identity and display information |
| `entry` | entry member name |
| `members` | member table: `description`, `instructions` (file path and body), `delegates` (delegable member names), `skills`, `knowledge` |
| `tools` | team-private tool plugins and their configuration, provided by the host through `ToolProvider` |
| `resources` | the set of paths members can read and write through `teamResources`: member instruction files, files under `skills/<name>` and `knowledge/<path>` |

Team members map to agent roles: member instructions become an appended system prompt section for the run (declaring that they cannot widen host permissions), a `tools` key in a member definition is preserved but has no effect, `skills` and `knowledge` limit readable material, and the model comes from the member's model selection resolved through `ModelResolver`. At runtime a member automatically gets `teamResources` (`list`, `read`, `write`, limited to that member's authorized paths, with writes through `TeamCatalog::write_resource`), gets `delegate` when it has `delegates` (`tasks[]` with 1 to 16 entries, spawns only authorized members, runs concurrently, merges results and usage into the return), and gets `requestInput` when it is the entry member and the caller allows supplementary input.

### Automation scheduling, claiming and recovery

1. `app` obtains scheduling ownership through an already opened data root. Each root has at most one scheduler, application processes compete for the same exclusive lease, and opening or closing windows does not change ownership. An automation record's `directory` must correspond to an authorized workspace root, and the session is validated separately inside that root. `AutomationStore::workspace_for_directory` resolves old absolute paths to the current `WorkspaceId`, and listing, updating, claiming and dispatch all match directories only through it; `agent` never compares path strings itself. On a match failure, keep the record and report it. The scheduling manager holds the document and lease throughout and does not hand them to run tasks while running.
2. `once` uses UTC milliseconds strictly later than the current time; `interval` anchors on `createdAt` with intervals from 300 to 2147483647 seconds; `daily` and `weekly` use `HH:mm` and a valid IANA time zone, with Monday through Sunday as 1 through 7. Daylight saving skips nonexistent wall times and takes the earlier occurrence for repeated wall times. Schedule the timer by the earliest due item, recompute against the wall clock at least every 60 seconds while pending times exist, and do not poll when the queue is empty.
3. Read the persisted snapshot and validate the task `id`, `revision` and current run. Manual requests are represented by a persistent `manual:true`. Write the new `run.id` and `running` and consume `manual` in one atomic replace that compares the disk revision, advancing `nextRunAt` or closing a one-time schedule if the current schedule item is due. Claiming is a short read-modify-write that does not span the run: on conflict, re-read and re-evaluate due times without overwriting other edits. Every successfully claimed `RunId` gets an independent wrap-up task, multiple automations can run in parallel, and the scheduling loop continues with other due items immediately after claiming. Start the run only after receiving confirmation of the successful persistent write. Before claiming, check whether the bound session is busy; if busy, do not claim, keep the pending state and retry in about 3 seconds; on storage read or write errors, back off with increasing intervals rather than spinning. If the run preparation phase encounters the session lock again, only fall back or reschedule when it can confirm this request was neither accepted nor sent and the claim still matches. Updates, pauses and cancellations of this automation are allowed during a run, and updates compare `id` and `revision`.
4. A task bound to a `sessionFile` continues the authorized main session. Without a binding, create a new session for each run and persist the generated file name by `run.id` before sending the request. Save the association `{taskId, runId, name}` in the session's original user message record. The run's wrap-up task merges its result into the freshly reloaded latest snapshot by `run.id`, keeping scheduling edits made concurrently. Each task's `runs` keeps only the most recent 30 entries at claim time (the old version had the same limit), and older records are dropped in that claim write, with no page-by-page truncation or batch cleanup; lists paginate at that size. Duplicate schedule slots missed during a run are coalesced forward; overdue items without a claimed run execute at most one due instance at startup.
5. On exit, stop dispatch first, then propagate cancellation to all in-flight runs and wait for them to commit results within one total deadline, returning `agent.shutdown_timeout` on timeout. After startup, obtain ownership of the same data root, check and repair leftover `running` as `interrupted` (`cancelled` when a persistent `cancelledAt` exists), keeping advanced `nextRunAt` values and existing session content. Neither a successful claim that was never dispatched nor a dispatch whose terminal state write failed may automatically replay the same run during recovery. An explicit user retry generates a new run ID and keeps the old record.
6. Pausing prevents future scheduling, and running tasks may wrap up. Cancellation synchronously persists disablement and clears the manual queue, and sends a cancellation request to the running task. Deletion requires explicit confirmation for that record and that no run is executing. Corruption or ordinary read-write failures prevent further claiming, keep the original file and give `app` a recoverable typed state.

### Concurrency constraints

Only one active run per session at a time. Multiple sessions may run in parallel. Tool parallelism is decided by the tool declaration (`parallel`/`sequential`), and write operations on the same canvas are ordered (guaranteed by `app`'s canvas tools).
## Contracts

### Public interface

```rust
use futures::future::BoxFuture;
use std::time::Duration;
use types::{CancellationToken, RunId};

pub struct AgentRuntime { }
impl AgentRuntime {
    pub fn new(dependencies: AgentDependencies) -> Result<Self, AgentError>;
    pub async fn open_session(&self, workspace: WorkspaceId, file: Option<SessionFile>) -> Result<SessionHandle, AgentError>;
    pub async fn create_session(&self, workspace: WorkspaceId) -> Result<SessionHandle, AgentError>;
    pub async fn create_session_with_file(&self, workspace: WorkspaceId, file: SessionFile) -> Result<SessionHandle, AgentError>;
    pub async fn fork_session(&self, source: &SessionHandle, entry_id: &str, point: ForkPoint) -> Result<ForkedSession, AgentError>;
    pub async fn fork_session_at_end(&self, source: &SessionHandle) -> Result<ForkedSession, AgentError>;
    pub async fn list_sessions(&self, workspace: &WorkspaceId) -> Result<Vec<SessionSummary>, AgentError>;
    pub async fn send(&self, session: &SessionHandle, message: UserMessage, options: RunOptions) -> Result<SendOutcome, AgentError>;
    pub async fn send_with_context(&self, session: &SessionHandle, message: UserMessage, options: RunOptions, context: Option<FrozenProjectContext>) -> Result<SendOutcome, AgentError>;
    pub async fn stop(&self, run: &RunId) -> Result<(), AgentError>;
    pub async fn prompt_decisions(&self, session: &SessionHandle) -> Result<Vec<PromptDecisionView>, AgentError>;
    pub async fn subscribe(&self, session: &SessionHandle) -> Result<(SessionSnapshot, EventStream), AgentError>;
    pub async fn queue(&self, session: &SessionHandle) -> Result<AgentQueue, AgentError>;
    pub async fn edit_queued(&self, session: &SessionHandle, command: QueueCommand) -> Result<QueueOutcome, AgentError>;
    pub async fn apply(&self, session: &SessionHandle, command: AgentCommand) -> Result<CommandOutcome, AgentError>;
    pub async fn start_automations(&self) -> Result<(), AgentError>;
    pub async fn stop_automations(&self, timeout: Duration) -> Result<(), AgentError>;
    pub async fn automations(&self, workspace: WorkspaceId) -> Result<Vec<Automation>, AgentError>;
    pub async fn update_automation(&self, workspace: WorkspaceId, command: AutomationCommand) -> Result<Vec<Automation>, AgentError>;
}

#[non_exhaustive]
pub enum SendOutcome {
    Prepared(RunHandle),
    Queued { run_id: RunId, message_id: String, queue_revision: u64 },
}

pub type RunCompletion = BoxFuture<'static, RunOutcome>;

pub struct RunHandle { }
impl RunHandle {
    pub fn id(&self) -> &RunId;
    pub fn start(&self) -> Result<(), AgentError>;
    pub fn completion(&self) -> RunCompletion;
}

#[non_exhaustive]
pub enum CommandOutcome {
    SessionChanged(SessionSnapshot),
    Branched(SessionHandle),
    Prepared(RunHandle),
}

pub enum ForkPoint {
    Through,
    Before,
}

pub struct UserMessageDraft {
    pub text: String,
    pub mentions: Vec<AgentMention>,
    pub attachments: Vec<Attachment>,
}

pub struct ForkedSession {
    pub session: SessionHandle,
    pub draft: Option<UserMessageDraft>,
}

pub struct EventStream { }
impl EventStream {
    pub async fn next(&mut self) -> Option<SessionDelivery>;
}

#[non_exhaustive]
pub enum SessionDelivery {
    Event { sequence: u64, event: AgentEvent },
    ResyncRequired,
}

#[non_exhaustive]
pub enum AgentEvent {
    Plan(PlanState),
    Goal(Option<GoalState>),
    GoalRound { reply_to: String },
    Text { block_id: String, delta: Option<String>, content: Option<String>, done: bool },
    Thinking { block_id: String, delta: Option<String>, content: Option<String>, done: bool },
    Retry { block_prefix: String, reply_to: Option<String> },
    Compaction { active: bool },
    Tool { block_id: String, call: ToolCallView },
    Question(QuestionRequest),
    Error { error: AppError },
    Session { file: SessionFile, run_id: RunId },
    UserMessage(UserMessageView),
    SubAgent(SubAgentView),
    SubAgentEvent { file: SessionFile, run_id: RunId, event: Box<AgentEvent> },
    Report(ReportView),
    PeerMessage(PeerMessageView),
    Accepted { run_id: RunId, message: QueuedMessage, mode: DeliveryMode },
    Queue(AgentQueue),
    Stats { stats: AgentStats, context: Option<ContextUsage> },
    Done { run_id: RunId, outcome: RunOutcome },
}

pub trait Tool: Send + Sync {
    fn definition(&self) -> ToolDefinition;
    fn execute(&self, call: ToolInvocation, context: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>>;
}

pub enum ExecutionMode { Parallel, Sequential }
pub enum ToolAccess { ReadOnly, Mutating }

#[non_exhaustive]
pub enum RunOutcome {
    Completed,
    Failed(AgentError),
    Cancelled,
    Interrupted,
    Limited(AgentError),
    ResultUnknown(AgentError),
}

pub type ModelEvents = futures::stream::BoxStream<'static, Result<providers::TextEvent, providers::ProviderError>>;

pub trait ModelStream: Send + Sync {
    fn stream(&self, selection: ModelSelection, request: providers::TextRequest, cancel: CancellationToken)
        -> BoxFuture<'_, Result<ModelEvents, providers::ProviderError>>;
}

pub trait SessionStore: Send + Sync {
    fn list(&self, workspace: WorkspaceId) -> BoxFuture<'_, Result<Vec<SessionListing>, AgentError>>;
    fn load(&self, workspace: WorkspaceId, file: SessionFile) -> BoxFuture<'_, Result<StoredSession, AgentError>>;
    fn create(&self, workspace: WorkspaceId, file: SessionFile, bytes: Vec<u8>)
        -> BoxFuture<'_, Result<SessionRevision, AgentError>>;
    fn replace(&self, workspace: WorkspaceId, file: SessionFile, expected: SessionRevision, bytes: Vec<u8>)
        -> BoxFuture<'_, Result<SessionRevision, AgentError>>;
    fn append(&self, workspace: WorkspaceId, file: SessionFile, expected: SessionRevision, appended: Vec<u8>)
        -> BoxFuture<'_, Result<Option<SessionRevision>, AgentError>>;
}

pub trait AttachmentStore: Send + Sync {
    fn snapshot_media(&self, workspace: WorkspaceId, source: MentionMedia, cancel: CancellationToken)
        -> BoxFuture<'_, Result<MentionMedia, AgentError>>;
    fn read(&self, workspace: WorkspaceId, reference: ImageReference, cancel: CancellationToken)
        -> BoxFuture<'_, Result<Vec<u8>, AgentError>>;
    fn publish(&self, workspace: WorkspaceId, image: ImageInput, cancel: CancellationToken)
        -> BoxFuture<'_, Result<ImageReference, AgentError>>;
}

pub trait QuestionSink: Send + Sync {
    fn ask(&self, request: QuestionRequest, cancel: CancellationToken)
        -> BoxFuture<'_, Result<QuestionAnswer, AgentError>>;
    fn approve<'a>(&'a self, request: ApprovalRequest, cancel: CancellationToken)
        -> BoxFuture<'a, Result<ApprovalDecision, AgentError>>;
}

pub trait SkillCatalog: Send + Sync {
    fn load(&self, workspace: WorkspaceId, cancel: CancellationToken)
        -> BoxFuture<'_, Result<PromptResources, AgentError>>;
}

pub trait TeamCatalog: Send + Sync {
    fn list(&self, workspace: WorkspaceId, cancel: CancellationToken)
        -> BoxFuture<'_, Result<Vec<TeamSummary>, AgentError>>;
    fn load(&self, workspace: WorkspaceId, team_id: String, cancel: CancellationToken)
        -> BoxFuture<'_, Result<TeamDefinition, AgentError>>;
    fn write_resource(&self, workspace: WorkspaceId, team_id: String, path: String, content: String, cancel: CancellationToken)
        -> BoxFuture<'_, Result<(), AgentError>>;
}

pub struct TeamSummary {
    pub name: String,
    pub display_name: String,
    pub description: String,
    pub remote: bool,
    pub enabled: bool,
}

pub trait ModelResolver: Send + Sync {
    fn resolve<'a>(&'a self, request: ModelResolveRequest, cancel: CancellationToken)
        -> BoxFuture<'a, Result<ModelSelection, AgentError>>;
}

pub struct ModelResolveRequest {
    pub provider_id: String,
    pub model_id: String,
    pub thinking_level: Option<providers::ThinkingLevel>,
    pub protocol: Option<providers::Protocol>,
}

pub trait ToolProvider: Send + Sync {
    fn tools<'a>(&'a self, request: ToolRequest, cancel: CancellationToken)
        -> BoxFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>>;
}

pub struct ToolRequest {
    pub workspace: WorkspaceId,
    pub session: Option<SessionFile>,
    pub run_id: RunId,
    pub scope: ToolScope,
    pub team_member: Option<String>,
}

#[non_exhaustive]
pub enum ToolScope { Main, Child, Scheduled, PromptHelp }

pub trait Clock: Send + Sync {
    fn wall_time_ms(&self) -> i64;
    fn sleep(&self, duration: Duration, cancel: CancellationToken) -> BoxFuture<'_, ()>;
}

pub trait RunAdmission: Send + Sync {
    fn bind(&self, run: InternalRun, completion: RunCompletion, cancel: CancellationToken)
        -> BoxFuture<'_, Result<(), AgentError>>;
}

pub trait AutomationStore: Send + Sync {
    fn claim_scheduler(&self) -> BoxFuture<'_, Result<Box<dyn AutomationLease>, AgentError>>;
    fn load(&self) -> BoxFuture<'_, Result<AutomationSnapshot, AgentError>>;
    fn workspace_for_directory(&self, directory: &str)
        -> BoxFuture<'_, Result<Option<WorkspaceId>, AgentError>>;
}

pub trait AutomationLease: Send + Sync {
    fn replace<'lease>(&'lease self, expected: &'lease AutomationRevision, bytes: &'lease [u8])
        -> BoxFuture<'lease, Result<AutomationRevision, AgentError>>;
}
```

```rust
pub struct WorkspaceId(String);
pub struct SessionFile(String);
impl SessionFile {
    pub fn prompt_help(node_id: &str) -> Result<Self, AgentError>;
    pub fn prompt_help_node(&self) -> Option<&str>;
}
pub struct SessionRevision(String);
pub struct AutomationRevision(String);
pub struct SessionHandle { }
pub struct SessionSummary {
    pub file: SessionFile,
    pub session_id: SessionId,
    pub name: Option<String>,
    pub modified_ms: i64,
    pub message_count: usize,
    pub readonly: bool,
    pub parent_file: Option<SessionFile>,
    pub running: bool,
    pub run_id: Option<RunId>,
}
pub struct StoredSession { pub bytes: Vec<u8>, pub revision: SessionRevision }
pub struct SessionListing { pub file: SessionFile, pub revision: SessionRevision, pub modified_ms: i64, pub bytes: u64 }
pub struct SessionSnapshot {
    pub sequence: u64,
    pub file: SessionFile,
    pub session_id: SessionId,
    pub name: Option<String>,
    pub messages: Vec<SessionMessage>,
    pub plan: PlanState,
    pub goal: Option<GoalState>,
    pub sub_agents: Vec<SubAgentView>,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
    pub thinking_level: Option<providers::ThinkingLevel>,
    pub parent_file: Option<SessionFile>,
    pub running: bool,
    pub scheduled: bool,
    pub run_id: Option<RunId>,
    pub queue: AgentQueue,
    pub stats: AgentStats,
    pub context_usage: Option<ContextUsage>,
    pub readonly: bool,
    pub terminal: Option<RunOutcome>,
    pub prompt_decisions: Vec<PromptDecisionView>,
}
pub enum PromptDecision {
    Accepted,
    Discarded,
}
pub struct PromptDecisionView {
    pub call_id: String,
    pub node: String,
    pub decision: PromptDecision,
}
pub struct FrozenProjectContext { }
impl FrozenProjectContext {
    pub fn with_prompt_help_context(self, text: impl Into<String>) -> Self;
    pub fn prompt_help_context(&self) -> Option<&str>;
}
pub struct SessionMessage {
    pub id: String,
    pub entry_id: String,
    pub role: SessionMessageRole,
    pub content: String,
    pub parts: Vec<MessagePart>,
    pub reply_to: Option<String>,
    pub error: Option<AppError>,
    pub streaming: bool,
    pub attachments: Vec<Attachment>,
    pub mentions: Vec<AgentMention>,
    pub automation: Option<AutomationSource>,
    pub queue_id: Option<String>,
    pub delivery: Option<DeliveryMode>,
    pub report: Option<ReportView>,
    pub peer_message: Option<PeerMessageView>,
}
pub struct ModelSelection {
    pub provider_id: String,
    pub protocol: providers::Protocol,
    pub model_id: String,
    pub thinking_level: providers::ThinkingLevel,
    pub connection_revision: String,
    pub context_window: u64,
    pub max_output_tokens: u64,
}
pub struct RunOptions { pub delivery: Option<DeliveryMode>, pub selection: Option<ModelSelection> }
pub struct UserMessage { pub content: String, pub attachments: Vec<Attachment>, pub mentions: Vec<AgentMention>, pub automation: Option<AutomationSource> }
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub prompt_snippet: Option<String>,
    pub prompt_guidelines: Vec<String>,
    pub parameters: serde_json::Value,
    pub execution_mode: ExecutionMode,
    pub access: ToolAccess,
    pub timeout: Option<Duration>,
}
pub struct ToolContext {
    pub run_id: RunId,
    pub session: SessionHandle,
    pub cancel: CancellationToken,
    pub questions: Arc<dyn QuestionSink>,
}
impl ToolContext {
    pub fn plan_active(&self) -> bool;
    pub fn progress(&self, update: ToolUpdate);
}
pub struct ToolUpdate { pub content: Vec<ToolContent>, pub details: Option<serde_json::Value> }
pub struct ToolOutput {
    pub content: Vec<ToolContent>,
    pub failed: bool,
    pub details: Option<serde_json::Value>,
    pub usage: Option<providers::TokenUsage>,
}
pub struct MentionMedia { pub path: String, pub mime_type: String }
pub struct SkillEntry { pub name: String, pub display_name: String, pub description: String, pub location: String, pub disable_model_invocation: bool }
pub struct HostEnvironment { pub platform: String, pub time_zone: String, pub system_prompt: Option<String> }
pub struct PromptResources {
    pub instructions: String,
    pub global_instructions: String,
    pub memory: Option<String>,
    pub skills: Vec<SkillEntry>,
    pub system_prompt: Option<String>,
    pub platform: String,
    pub time_zone: String,
}
pub struct GoalState {
    pub id: String,
    pub revision: u64,
    pub objective: String,
    pub status: GoalStatus,
    pub rounds: u32,
    pub max_rounds: u32,
    pub reason: Option<String>,
    pub running: bool,
}
impl AgentRuntime {
    pub async fn close_session(&self, session: &SessionHandle) -> Result<(), AgentError>;
}
pub enum AgentCommand {
    Rename { name: String, expected: Option<SessionRevision> },
    Branch { entry_id: Option<String>, reply_to: Option<String> },
    Resend { message_id: String, options: RunOptions },
    DeleteMessages { entry_ids: Vec<String>, reply_to: Option<String> },
    Compact { instructions: Option<String>, options: RunOptions },
    Plan { enabled: bool },
    Goal(GoalCommand),
    StartGoal { id: String, revision: u64, options: RunOptions },
    PromptDecision { call_id: String, node: String, decision: PromptDecision },
}
```

`AgentRuntime::new` returns `Result<Self, AgentError>`; a duplicate tool name returns `agent.tool_duplicate` at each run assembly. Contract changes are all additive (new ports and methods, new fields), and the replacement of the static `tools` with `tool_provider` in `AgentDependencies` is breaking, affecting the `app` that instantiates it (assembly and tests); the new `ToolOutput` and `SkillEntry` fields and the return type of `SessionStore::list` are likewise adjusted by `app`'s adapters, and the extensions to `TeamDefinition` and `TeamCatalog` affect `app`'s team catalog adapter and `connectors`. `WorkspaceId` is allocated by the host and doubles as the session header's `cwd`; it does not grant path access, and actual reads and writes are still verified by `SessionStore` and `AttachmentStore`. `SessionSummary::name` contains no interface copy such as "新对话" (New conversation); `ui` provides the fallback.

```rust
#[non_exhaustive]
pub enum ApprovalRequest {
    Command(CommandApproval),
    Patch(PatchApproval),
}

pub struct CommandApproval {
    pub call_id: String,
    pub command: Vec<String>,
    pub working_directory: String,
    pub reason: Option<String>,
    pub unsandboxed: bool,
}

pub struct PatchApproval {
    pub call_id: String,
    pub files: Vec<PatchFileView>,
    pub reason: Option<String>,
}

#[non_exhaustive]
pub enum ApprovalDecision {
    Approved,
    Denied,
    Abort,
}

pub trait ExecutionHost: Send + Sync {
    fn environment<'a>(&'a self, request: ExecutionRequest, cancel: CancellationToken)
        -> BoxFuture<'a, Result<ExecutionEnvironment, AgentError>>;
    fn files<'a>(&'a self, workspace: WorkspaceId, cancel: CancellationToken)
        -> BoxFuture<'a, Result<Arc<dyn WorkspaceFiles>, AgentError>>;
}

pub struct ExecutionRequest {
    pub workspace: WorkspaceId,
    pub run_id: RunId,
    pub scope: ToolScope,
}

pub struct ExecutionEnvironment {
    pub root: std::path::PathBuf,
    pub protected_paths: Vec<std::path::PathBuf>,
    pub temporary_directory: std::path::PathBuf,
}
```

`approve` is a `QuestionSink` method with a default implementation that returns `Denied`, so a host without an approval channel allows no command or patch. The method set of `WorkspaceFiles` follows a subset of `ExecutorFileSystem` (read, write, metadata, create directory, delete, copy, list directory), with sandbox context parameters removed from the signatures, implemented by `app` through `workspace`: writes use atomic publication and revision comparison, paths are validated component by component, and protected paths and paths outside the workspace root return errors. `AgentDependencies` gains an optional `execution_host`: when it is absent, `exec_command`, `write_stdin` and `apply_patch` are not registered. `ExecutionEnvironment` is constructed with `new(root, protected_paths, temporary_directory)`. Contract changes are additive, affecting `app`'s assembly and the `QuestionSink` adapter.


| Type | Fields and behavior |
|---|---|
| `WorkspaceId`, `SessionFile`, `SessionHandle` | `WorkspaceId` is the host-allocated identity of an active workspace. `SessionFile` validates file names. `SessionHandle` binds the workspace, file and session ID, and aliases of the same directory entry share a run slot. The host revokes access when the workspace closes. |
| `SessionSummary`, `SessionListing`, `StoredSession`, `SessionRevision` | A list item carries the file name, session ID, optional display name, last activity time, message count, read-only state, parent session, run state and run ID; subagent sessions are not shown. `SessionFile::prompt_help` and `prompt_help_node` identify node-bound prompt-help files. `SessionStore::list` returns the revision, modification time and size for each file, and `agent` caches parsed summaries by (file, revision), calling `load` only for uncached files or files whose revision changed. A single corrupt or unreadable file does not fail the whole list: that file gets a `readonly` summary, with the session ID and display name taken from whatever header and leading entries can be confirmed and the rest from the file name; opening a corrupt session returns a read-only handle whose snapshot contains only confirmable leading entries, all write commands return `agent.session_invalid`, and the original file bytes stay unchanged. `StoredSession` contains the complete bytes and an opaque revision. The host revision verifies both the directory entry identity and the content. Missing, corrupt and ordinary read failures are handled separately. |
| `PromptDecision`, `PromptDecisionView` | A prompt-help proposal decision is `Accepted` or `Discarded`. A projected decision view carries `call_id`, `node` and `decision`; `SessionSnapshot.prompt_decisions` and `AgentRuntime::prompt_decisions` return one entry per call ID in first-seen order, with the last decision winning. |
| `UserMessage`, `RunOptions`, `ModelSelection` | A message carries the text, at most 20 host-validated attachments, mentions and the automation source; the message ID is generated at first persistence. Run options carry the delivery mode and model selection; the model selection carries the provider ID, protocol, model ID, thinking tier, connection revision, context window and output limit. A new run requires a valid model selection, and appended messages reuse the current run's configuration. |
| `QueueCommand`, `QueueOutcome` | Edit, take back and reassign use the current `run_id`, message ID and queue revision. Success returns the updated queue and the affected message; queued messages allow text only. A revision mismatch or an already dequeued message returns a conflict. |
| `AgentCommand`, `CommandOutcome` | Rename, branch, resend, delete messages, explicit compaction, plan and goal commands, and `PromptDecision` for prompt-help proposals. Branching returns a new session handle, resend, compaction and actively starting a goal round return a prepared run handle, and the rest return the updated session state. `PromptDecision` requires an idle session and returns the changed snapshot with the updated `prompt_decisions`; a matching Accepted decision is accepted only for the node named by the prompt-help session file. History rewrites use the revision that was read, and destructive operations are confirmed through the host. |
| `SessionSnapshot`, `EventStream` | The snapshot contains the sequence number, history projection, in-flight blocks, queue, plan, goal, child sessions, run state and visible terminal state. Establishing the snapshot and registering the subscription share one observation boundary. A bounded stream that falls behind first delivers one `ResyncRequired` and then ends. |
| `ToolDefinition`, `ToolInvocation`, `ToolContext`, `ToolOutput` | The definition carries the name, model description, parameter schema, `prompt_snippet`, `prompt_guidelines`, execution mode, access category and timeout. A call contains the model call ID and the complete arguments. The context contains the owning run, the authorized session, the cancellation token and the `QuestionSink`, so built-in or host tools can ask questions for the current call. Returns protocol-independent content and result state. |
| `ImageInput`, `ImageReference` | The input carries the caller-specified image ID, content and MIME, and the output carries the fields needed for a historical attachment reference. Invalid references, digest mismatches and over-limit input use typed errors, and read failures do not modify history. |
| `QuestionRequest`, `QuestionAnswer` | The request carries ownership, the wait deadline and the form or plan content. The host accepts only the user answer corresponding to the current request. Cancellation or timeout clears the pending item, and a late answer returns invalid. |
| `InternalRun` | Contains the run ID, authorized workspace and session, source, source-correlation ID and `scheduled`. The source distinguishes a sub-run's parent run from a scheduling claim. `scheduled` marks an unattended run, and the host binds such a run as `Scheduled` whatever its source, so the binding matches the scope of its `ExecutionRequest`. `RunAdmission` confirms the binding after registering the terminal-state observer and must not wait for the terminal state during binding. A failed binding has its partial registration revoked by the host. |
| `PromptResources`, `TeamDefinition`, `Clock` | Resources contain the authorized instructions, skills and memory text. A team contains member roles and readable knowledge material. `Clock` provides wall time and cancellable interval waiting separately, and callers check cancellation and expiry after waiting. |
| `AgentDependencies` | Register the model stream, model resolution, sessions, attachments, resources, tool provider, team catalog, host environment, host interaction, automation store and clock according to the ports needed. Use shareable trait objects. |
| `HostEnvironment`, `PromptResources` | `HostEnvironment` gives the process-level default platform, time zone and system prompt (from the `agentSystemPrompt` setting). The same-named fields in `PromptResources` override it when non-empty: precedence is per-load resources, then the host environment, then the built-in default. |
| `ApprovalRequest`, `ApprovalDecision` | The request carries ownership, the complete command or patch file views, the working directory and whether the sandbox is bypassed; the answer is only approve, deny or abort. An unanswered request expires with cancellation, timeout or the end of the run. |
| `ExecutionHost`, `ExecutionEnvironment`, `WorkspaceFiles` | The host gives the workspace root, protected paths, a private temporary directory and a root-constrained file port. `agent` never derives paths from a `WorkspaceId`. |

Public inputs are created with private fields, constructors or builders. Sending a new message, resending, explicit compaction and actively starting a goal all return `Prepared` first, retaining the session run slot, run ID and cancellation token. Call `RunHandle::start` after the host registers the task and binds the project, session, canvas and authorization the run belongs to. The preparation phase performs no requests and commits no session changes other than reserving the run slot. At start it re-validates the session version and the command prerequisites. History resend, compaction and goal changes commit per the corresponding revision after a successful start.

Start and cancellation races use the same run state. After a first successful start, repeated calls are idempotent; cancelling before start returns `agent.cancelled`. Stopping or dropping the sole start handle before start publishes a cancellation terminal state and releases only the session slot held by that run ID. `RunCompletion` observes only terminal states, and holding it does not extend the start handle's lifetime. The host registers this observer before confirming the binding, so a terminal state can be observed after binding, before start and after start. A run known to be terminal can be stopped repeatedly; an unknown or already released run returns `agent.run_not_found`. Scheduling and delegation also register the same terminal-state observer through `RunAdmission` and start only after acknowledgement.

Sending to a run that has not started or is wrapping up returns `agent.run_active`. Sending to an active run enqueues by delivery mode and keeps the original project, canvas and authorization bindings. `send_with_context` behaves like `send` with the supplied `FrozenProjectContext` on immediate and queued paths without calling `freeze`; `send` delegates with `None`. On a prompt-help session with an active run, `send_with_context` returns `agent.run_active` regardless of the requested delivery mode. `create_session_with_file` creates an in-memory draft with the given filename and rejects an existing file; `prompt_decisions` returns the projected decisions of a session. `SessionFile::prompt_help` validates the node ID subset `[a-z0-9_-]{1,64}` and builds `prompt-help-<node_id>.jsonl`; `prompt_help_node` returns the node ID only for a valid prompt-help filename. On completion, confirmable records are persistently committed first, then the single `Done` is published. Releasing a subscription or a started run handle does not stop the run. When a project closes, the host stops dispatch first and releases session capabilities after the run wraps up.

`AutomationLease` holds the host's exclusive scheduling right, and releasing it ends the current ownership. `AutomationSnapshot` distinguishes a missing file from complete readable bytes and carries the `AutomationRevision` used for comparison. `replace` is responsible for permissions, the lease, revision and atomic replacement, and a write failure does not advance the run. `start_automations` starts dispatch while holding the lease and after recovery completes, and repeated calls are idempotent. `stop_automations` stops dispatch and requests wrap-up; a timeout returns a typed error and keeps the active lease. `automations` may read from the snapshot, and `update_automation` is committed only by the scheduling owner, reloading on conflict.

### Required ports

| Port | Implemented by | Purpose |
|---|---|---|
| `ModelStream` | `app` selects the `providers` text client | Open one cancellable text stream per the current model selection, reusing the public request, event and error types. Tests script chunks and finish ordering. |
| `SessionStore` | `app` through `workspace` | List and read complete snapshots plus disk revisions. Create sessions exclusively inside the capability root, and commit appends and rewrites after revision comparison. Rewrites are atomic; a failed append is rolled back to the previous length. `append` has a default implementation that returns `None`, which asks the caller to use `replace` instead. |
| `AttachmentStore` | `app` through `workspace` | Read or publish external attachments by workspace identity and validated relative reference, creating exclusively or verifying an existing hash. Tests inject in-memory attachments, bad hashes and out-of-bounds references. |
| `RunAdmission` | `app` | Bind the task and minimal capabilities that scheduling and delegated runs belong to. Tests use a fake host that can pause, reject or successfully confirm. |
| `AutomationStore` | `app` through `workspace` | Open the data root, acquire scheduling rights and read/write automation snapshots; write requests use atomic replacement and disk revision comparison; resolve old absolute directories to the current `WorkspaceId` |
| `Tool` (one implementation per tool) | adapters in `app` and `connectors`/`media` | canvas, workspace, assets, browser, search, fetch, ffmpeg, skill management, questions and so on |
| `SkillCatalog` | `app` | List skills and read `SKILL.md`, provide authorized global instructions, memory and project prompt resources. Tests inject fixed resources. |
| `TeamCatalog` | `app` | Read team definitions (`team.json`, member instructions, knowledge base) |
| `ModelResolver` | `app` | Resolve provider, model and thinking tier into a `ModelSelection` with protocol, connection revision and limits; shared by automation, teams and subagents |
| `ToolProvider` | `app` (aggregating the `connectors` catalog and `app`'s own tools) | Return the authorized host tools per run by scope |
| `Clock` | `app` | Time for automation and retries; tests inject a fake clock |
| `QuestionSink` | `app` | Register questions, plan reviews or command and patch approvals bound to the project, session, run and call, waiting for a valid answer, cancellation or timeout. `ui` operates through `app`. `approve` denies by default. The authorization needed for tool execution is also verified by the host, and a denial returns a typed tool result. |
| `ExecutionHost` | `app` through `workspace` | Provide the execution environment and `WorkspaceFiles`. Tests inject a temporary directory and an in-memory file port. |

Tests inject in-memory session and scheduling stores (including claim conflicts and write faults), scripted model streams, fake tools, a fake question port and an advanceable clock.

### Events and errors

`AgentError` (`#[non_exhaustive]`, stable codes): `agent.session_not_found`, `agent.session_invalid` (session file corrupt or version unsupported), `agent.session_store_io` (ordinary read/write failure), `agent.session_write_conflict`, `agent.run_not_found` (a run never registered or already released), `agent.run_active` (the same session already has a run), `agent.model_unavailable`, `agent.provider_error` (the `providers` code is recorded in `AppError`'s `causes`), `agent.tool_failed` (a definite tool error), `agent.tool_result_unknown` (side effect or session result record pending verification), `agent.tool_duplicate` (duplicate tool name), `agent.context_overflow`, `agent.compaction_failed`, `agent.queue_conflict` (`revision` mismatch), `agent.invalid_command`, `agent.cancelled`, `agent.attachment_invalid`, `agent.attachment_read_failed`, `agent.attachment_publish_failed`, `agent.question_invalid`, `agent.plan_invalid`, `agent.goal_conflict`, `agent.run_failed`, `agent.automation_unavailable`, `agent.automation_conflict`, `agent.automation_store_invalid`, `agent.automation_store_io`, `agent.shutdown_timeout`, `agent.unsupported_reasoning_effort` (the model does not support the chosen thinking tier), `agent.mention_invalid`, `agent.nothing_to_compact` (no messages to compact), `agent.sandbox_unavailable` (the platform has no command sandbox or the sandbox cannot start), `agent.approval_invalid` (the approval request has expired or does not belong to the current call), `agent.fork_point_invalid` (the fork entry ID is unknown or does not match the requested point). Ordinary tool errors go back to the model as results. Cancellation, persistence failures and unconfirmed results that block subsequent operations are handed to `app` through the run terminal state.

Event field semantics:

| Event | Rules |
|---|---|
| `Text` / `Thinking` | The first increment is also the block start event, `delta` carries this increment and `content` is empty; at stream end a single `done: true` is sent, where `content` is the complete text and `delta` is empty. A retry uses `block_prefix` to delete the previous round's uncommitted blocks |
| `Tool` | At call start `status: Running` with the known arguments; another Running after the arguments are complete; on tool completion `Success/Error/Interrupted`, with `result` as the text result. `block_id` is the vendor block ID, and the call ID is independent |
| `Retry` | `block_prefix` is `"<this round's sequence>:"`; `reply_to` is the current task boundary. On receipt, discard uncommitted increments under that prefix, and the failed fragment does not enter history |
| `Queue` / `Accepted` | `Queue.revision` increments only when the queue changes; `Accepted` precedes `Queue`. A message already taken by the runtime can no longer be edited |
| `Stats` | Sent after each round's persistent commit; `context` is present only when the current run knows the context window |
| `Done` | The only terminal state, sent before the subscription closes; all confirmable content before it has been committed. `RunHandle::completion` observes the same terminal state |
| Snapshot | `sequence` is the session event sequence number. The subscription registers first, then takes the snapshot, and `EventStream` drops duplicate events with a sequence number not greater than the snapshot's; in-flight assistant content is returned with the snapshot as a `streaming` message |
| Subagents | Child session events are forwarded through `SubAgentEvent`; a subagent's `Done` is only a sub-event and does not change the parent run's terminal state |
| `Approval` | Sent when an approval request starts waiting, with the request ID and `ApprovalRequest`; after the answer, cancellation or expiry, the corresponding closing state is sent. The snapshot contains pending approvals |
| `ApprovalResolved` | Sent when approval ends, with the request ID and `Approved`, `Denied` or `Abort` |
| `CommandOutput` | Command output is coalesced per frame with the call ID, stream category and text; the complete result is still the tool result of the `Tool` event |
| `Patch` | Once before and once after applying a patch, with the files, added/removed line counts and result |
| `Checklist` | Sent after a successful `update_plan`, with an optional explanation and a list of `ChecklistItem { step, status }` where `status` is `pending`, `in_progress` or `completed`. The snapshot contains the latest checklist, rebuilt from the most recent successful `update_plan` call in session history, with no new record type |

### Data format

- Sessions are `<workspace>/.openflow/sessions/<name>.jsonl`, see [Session files](#session-files).
- Automation: `dirname(conf.path)/agentAutomations.json`, i.e. a file in the old data root that is a sibling of `settings.json`. A top-level array where each item is `{directory, task, manual?}`, and `directory` identifies the workspace through `AutomationStore::workspace_for_directory`; legacy records use the old absolute workspace path. `task` contains `id`, `revision`, `name`, `prompt`, `schedule`, optional `sessionFile`, `providerId`, `modelId`, optional `thinkingLevel` and `protocol`, `enabled`, `createdAt`, nullable `nextRunAt`, optional `cancelledAt`, `runs[]`. An unknown `protocol` defaults to `openai-completions`, and `app` writes the resolved protocol when saving. The schedule `kind` and parameters follow the old `automationSchema`.
- Run records are ordered newest first. Each item contains `id`, `startedAt`, optional `finishedAt`, `sessionFile`, `status`, optional `error`, with times in Unix milliseconds. Keep the five old states `running/completed/failed/interrupted/cancelled` and unknown fields. When the execution result cannot be confirmed, persist as `interrupted` with a safe reason, and the active task center shows `ResultUnknown`. A `cancelled` record on the recovery path persists the cancellation request, and executed operations may still exist. The interface list's `queued` is derived from `manual`; the old version kept only the most recent 30 runs per claim. The native version paginates the list at that size and keeps existing disk records. Historical error strings round-trip in their original format, and the interface uses typed state and cleaned information.
- Teams and skills: keep `packages/teams/storyboardTeam/` and `packages/skills/` from master and user-installed data in the same format.
- Mentions: `{id, label, source: canvas{...} | asset{path}, dataType, value}`; a canvas reference node resolves to `REFERENCE` with its canonical semantic address as the value.

### Concurrency and threading

Runs execute on `tokio`, and `AgentRuntime` is cloneable and `Send + Sync`. Model reads, port IO and scheduling waits are in the background, and the foreground thread only consumes `app` projections. Event streams are bounded, lagging subscriptions recover through the session snapshot, and approvals and the task center recover through `app`.

### Stability

Events and commands are `#[non_exhaustive]`, and only explicitly marked exchange data and persistence formats promise cross-version compatibility.

### Performance and platform

Record separately the time to the first text increment, peak memory during long thinking streams, the time from cancellation to terminal state, and the time to open a large history and to compact it. Compare against the same-machine old version using a fixed model replay and the same redacted session. Event backlogs are controlled by bounded queues and snapshot recovery, the session state lock is released during saves and tool waits, and command output is coalesced per frame. Time zone behavior is replayed with fixed samples, and the data root lease, system sleep and exit deadlines are verified on macOS, Windows and Linux separately. Commands and the sandbox are implemented only on macOS, running natively on Apple silicon, and on Intel architectures built with the `x86_64-apple-darwin` target and tested.

## Requirements for other modules

- `app` registers canvas, workspace, asset and similar operations as `Tool`s and hands them to this module through `ToolProvider` by scope; do not pass `Canvas*` types into this module. The `connectors` tool catalog is aggregated by `app` into `ToolProvider`, and tool names are decided by `app`.
- `app` implements `ModelResolver`, `TeamCatalog::list`/`write_resource`, `AttachmentStore::snapshot_media` and `SessionStore::list` with revisions and sizes, and calls `close_session` when a project closes.
- `app` owns the automation host lifecycle and requests dispatch stop, cancellation and wrap-up before the application exits. `ui` obtains active session projections and task snapshots through `app`.
- Open a span with `run_id` and `session_id` for each run and session, and record state and duration for automation claims and exits. Log fields are limited to IDs, counts, byte counts, durations, retry counts and end categories. Hand off UI localization with stable error codes; mapping rules are in [ui](ui.md#localization).
- `app` implements `ExecutionHost`: the workspace root; protected paths `.git/`, `.agent/`, `.openflow/`, `results/`, `openflow.toml` and the canvas files for commands (the file tools and `apply_patch` may edit the manifest and canvas files, and a write returns semantic diagnostics); the unreadable key and credential paths; a private temporary directory and `WorkspaceFiles` through `workspace`; implements `QuestionSink::approve` and keeps pending approvals in the task snapshot; treats directory changes caused by sandboxed commands as external modifications.
- `ui` adds error keys for `agent.sandbox_unavailable`, `agent.approval_invalid` and `agent.fork_point_invalid`, shows command and patch approvals without an "全部同意" (allow all), and also shows the `Checklist` todo list.
- `app` provides file tools on all platforms through `ToolProvider` (`read`, `ls`, `find`, `grep`, plus `write` and `edit` in non-read-only mode), web tools (fetch, search, browser) and MCP resource tools (`list_mcp_resources`, `list_mcp_resource_templates`, `read_mcp_resource`). Platforms other than macOS have no `exec_command`, and reading and searching rely entirely on these tools.
- For prompt-help sessions `app` selects the deterministic `prompt-help-<node>.jsonl` file, returns only the restricted host tool set (`read`, `ls`, `find`, `grep`, `semantic_query`, `semantic_canvas_query`, `read_skill`, `read_template`, `propose_prompt`) with no connector tools, builds and persists the context pack through `FrozenProjectContext`, validates and runs `propose_prompt` without writing, and applies an accepted proposal through one recipe transaction with an `openflowPromptDecision` record. Node ID rename moves the session file and permanent node deletion detaches it to a regular session file; `app` also re-exports `compile_prompt_for_preview` and exposes prompt-override preview through `preview_compilation_for_prompt`. `app` refuses a prompt-help send while the session runs with `agent.run_active` and rejects missing or locked targets with `app.prompt_help_target_missing` and `app.prompt_help_target_locked`.
- `ui` renders the inline AI help bar in the generation Inspector and the proposal card in the Assistant transcript, sends `PromptHelpTurn` with the live editor draft and queues prompt-help turns locally while a run is active. Proposals remain parsed session tool results and never file events; `ui` localizes the prompt-help error codes and diagnostics, uses the localized `image-prompting` skill name and description (`file_tree.skill.image_prompting`), and lists `image-prompting` in Skills and skill commands and mentions.

## Acceptance and testing

Acceptance items below. Run `cargo test -p agent` with scripted models and fake tools; no network is needed.

- **Session format**: round trips of header, `item`, `compaction` and `custom`, including new-format compaction records with `summary`, `firstKeptEntryId` and `details` and legacy records without `firstKeptEntryId` that project `replacement`; unknown records and fields preserved as-is and an unedited write-back byte-identical; projections of `openflowRewind` and `openflowDeleted`; branching creates a new file exclusively; the original file is kept on a disk revision conflict. Project sessions live in `.openflow/sessions`. Session files from `master` and the old `.agent/sessions` directory are outside project session loading. Refusal writes nothing. Preserve supported Openflow JSONL records and the documented recovery for damaged supported files. A new chat draft writes nothing until the first user message; legacy zero-message session files are hidden from history except before-forks; a copied project does not open the old `cwd`. Automatic titles run against a scripted model, sanitize output, survive failures and never overwrite manual or legacy names.
- **Forking**: a through fork of an assistant reply keeps the reply group and its tool-call/result pairs and leaves the source bytes unchanged; a before fork of a user message excludes that message and returns its draft text, mentions and attachments; unknown entry IDs return `agent.fork_point_invalid`; a source with an active run returns `agent.run_active`; forks of forks remain valid; attachment and image references stay readable after the source session file is deleted.
- **Run binding**: block host binding before start and confirm no model requests or tool calls. Cover send, resend, explicit compaction and goal start. Cancelling or abandoning before start releases the run slot, and a repeated start after starting starts only once. When subscription release, cancellation and an in-progress binding race, the registrant still sees the same terminal state. Scheduling and sub-runs bind permissions by their own run ID.
- **Conversation loop**: text, thinking, multi-round tools, parallel and sequential tools, tool errors returned to the model, question pause and answer, retries and fragment replacement, compaction triggers and summary projection, context overflow. Truncated or incomplete call batches are not dispatched.
- **Context budget and compaction**: `Auto`, `ModelMax` and `Custom` effective windows and the derived thresholds; the request output cap shrinks near the limit; pruning starts at 70% of the compact threshold; summary input contains only the leaving entries and one previous summary; a truncated or insufficient summary keeps the original context; three consecutive automatic failures stop automatic compaction; deleting a kept or anchor message removes it from later requests.
- **Cancellation**: during a model stream, a tool execution, a question wait, a subagent and queued messages; state is consistent after cancellation and produced content is kept.
- **Queues**: steer and followUp; `revision` conflicts on edit and take-back; messages already taken cannot be edited.
- **Plans and goals**: plan mode is read-only and executes after approval; the goal state machine with `revision`, `maxRounds` and blockage.
- **Subagents and teams**: delegation authorization, reports, peer messages, `inputRequired`, team member reads (including refusing authorization when the session is corrupt).
- **Automation**: use copies of `agentAutomations.json` generated by the old version covering `manual`, nullable times, run states and unknown fields. Check the behavior of the four schedule kinds under time zones, daylight saving jumps forward and back, and system time changes. Simulate two-window and two-process claims, a busy session, hard exits before and after the claim write, result write failure after dispatch, startup catch-up, pause and cancellation, confirming the same claim starts an agent run at most once and that the first request of a single-round model stub is not resubmitted by recovery.
- **Copied Codex files**: the files in `UPSTREAM.md` and `src/codex/` correspond one to one, and the revision matches this spec; the copied policy files are covered by `tests/sandbox.rs` and are not upstream tests.
- **Commands and sandbox** (macOS only, natively on Apple silicon, with Intel running on `x86_64-apple-darwin`): writes inside the writable roots succeed; writes outside the roots and to `protected_paths` are rejected; `unreadable_paths` cannot be read; under `ReadOnly` only temporary files can be written; network access is rejected; a retry without the sandbox after a rejection requires a new approval; the `Scheduled` scope never requests approval; cancellation terminates the entire process group; output truncation and event coalescing.
- **Approvals**: requests bind the project, session, run and call ID; old answers after cancellation, timeout or a project switch return `agent.approval_invalid`; there is no "本会话一律同意" (always allow for this session); a host without an approval channel denies by default.
- **Patches**: `apply_patch` goes only through `WorkspaceFiles`; out-of-root paths, protected paths and revision conflicts are rejected and the original files stay unchanged; rejected in plan mode.
- **Todo checklist**: `update_plan` success emits `Checklist`; the snapshot rebuilds the latest checklist from history; also available in plan mode, child sessions and scheduled runs.
- **Event recovery**: increments produced concurrently when the test snapshot is established, resubscription after falling behind, in-progress questions and terminal state retention. Restore the interface from the new snapshot and subsequent events, and compare the final state against the persisted session.
- **Reasoning replay**: reuse block data from the same provider and protocol, and verify scoping when reopening a session, switching providers or protocols, or replacing a same-named provider connection. Failed or cancelled streams must leave no replay data usable for the next request. Raw data is absent from snapshots, events, summary input and logs.
- **Prompts**: snapshots of `buildSystemPrompt` conditional blocks and interpolation; length limit.
- **Logging**: no prompt or reply content enters `info` or above.
- **Tool scopes**: the built-in tool sets of the five scopes match the table above; duplicate host tool names are rejected; in plan mode write capabilities are rejected at the entry and the command sandbox drops to read-only, inherited by sub-runs. A prompt-help session file derives `ToolScope::PromptHelp`; the built-in set is empty, and `run_tools` rejects a host tool with `ToolAccess::Mutating` offered in `PromptHelp` with `agent.tool_failed`.
- **Prompt help sessions**: `SessionFile::prompt_help` and `prompt_help_node` accept valid node IDs and reject invalid characters and over-length IDs; a regular session returns `None` for `prompt_help_node`. `create_session_with_file` rejects an existing file and writes nothing until the first user message; `send_with_context` uses the supplied context and a prompt-help session with an active run returns `agent.run_active` for every delivery mode. Context selection attaches `prompt_help_context` only for the current turn and skips old prompt-help images; `PROMPT_HELP_INSTRUCTIONS` is appended only for prompt-help sessions. `openflowPromptDecision` records round-trip, project one entry per call ID with the last decision winning in first-seen order, require an idle session, accept `Accepted` only for the node named by the session file, and leave old session files with an empty decision list.
- **Prompt help proposals**: `propose_prompt` returns validation JSON and never writes; invalid output sets `failed`; diagnostics cover parse errors, unresolved or forbidden references, locked nodes and the neutral-schema model-unavailable warning. `prompt_proposals_from_snapshot` projects `Pending`, `Valid`, `Invalid`, `Accepted`, `Discarded` and `Superseded` statuses, keeps the latest `propose_prompt` call in the latest assistant turn actionable, and preserves `basePrompt`. Accepting a proposal is one project transaction with a matching decision record, supports idempotent retry and leaves the node unchanged on stale, locked, missing, running, invalid or conflicting input.
- **Automation manager**: when two tasks come due at the same time, both model requests start before the first run ends; updates and cancellations during a run succeed; a busy session retries in about 3 seconds; storage errors back off; directories are matched only through `workspace_for_directory`; `runs` does not exceed 30 entries after a claim; `stop_automations` cancels all runs and returns within the total deadline.
- **Retries**: only the retryable `ProviderError` categories are retried; cancellation and authorization are checked before each retry; failed fragments are persisted and suppressed on the next attempt.
- **Session list**: a directory containing a corrupt file still returns a list; caching by (file, revision); a corrupt session opens with a read-only handle and its original file bytes stay unchanged.
- **Mentions and attachments**: every mention validation rule, snapshot copying and failure cleanup, the text attachment limit and BOM, video blocks, `/skill:` expansion.
- **Session naming and thinking tiers**: the four automatic-naming triggers and the 60-character truncation; `off` normalization and `agent.unsupported_reasoning_effort`; compaction of a session with no valid messages returns `agent.nothing_to_compact`.
- **Teams and subagents**: `spawn_agent` concurrency and waiting, `delegate`, the `teamResources` authorization scope, `list_agents`/`send_message` and `inputRequired` pausing, round trips of child sessions and mailbox records, read-only display of old `subAgent` records.
- **Built-in skills**: the `image-prompting` built-in skill is registered with category `Creative`, carries its prompt-writing guide, and the interface maps `image-prompting` to the localized name and description keys.
- **State release**: a session can be reopened after closing, and run registrations are released after the terminal state.

## Open questions

- **Deviation of token estimation for CJK text**: compaction triggers, request sizing and output caps depend on one shared token estimator. The compaction task measures the deviation with long Chinese session fixtures, and when it underestimates, the adapter adds character estimation.
- **Deprecation of `sandbox-exec`**: Apple has marked `sandbox-exec` deprecated. The current approach follows the upstream invocation; if a later system version removes or restricts it, alternatives must be evaluated separately. Sandboxes on platforms other than macOS are outside this spec and are designed separately when added.
- **Upstream tracking (owner)**: whether to regularly merge upstream changes after the pinned revision, and the cadence and test threshold for merges, are decided by the owner. Until then the revision is not changed.
