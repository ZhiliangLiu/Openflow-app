# Agent work order

## 1. Overview

Implement the [agent module specification](../../architecture/modules/agent.md): write the turn loop, tool framework, command and patch tools, macOS sandbox and multi-agent v2 in `crates/agent`, copy Codex's Seatbelt policy files, and integrate Openflow's session records, model adaptation, teams, automation and host ports. For copying rules see [crates/AGENTS.md](../../../crates/AGENTS.md#copied-upstream-code); for the source mapping see [the specification's Codex sources](../../architecture/modules/agent.md#codex-source). Accept real session storage, canvas undo, approvals and scheduling leases through `app`'s headless integration acceptance.

## 2. Implementer rules

- Work in a separate worktree, change only the files listed by the task, and follow the [Rust conventions](../../../crates/AGENTS.md) and [migration dependency rules](../AGENTS.md).
- Files written by Openflow contain no comments; outside tests, `unwrap` and `panic!` are forbidden, and `unsafe` is forbidden. Use only dependencies already approved by the migration plan; new dependencies are registered only in AGX-1.
- Copied files are handled per [Copied upstream code](../../../crates/AGENTS.md#copied-upstream-code): keep upstream comments, license headers and `unsafe`, and state the source path, pinned revision and `verbatim` or `adapted` on the first line of the file.
- Copying method: use `gh api repos/openai/codex/contents/codex-rs/<path>?ref=01bc072f45c6283e3af55b9d4ab32f88c9818a91` or a local clone at the same revision to obtain files, and map target paths per the specification's path rule (`codex-rs/<crate directory>/src/<relative path>` to `crates/agent/src/codex/<crate directory, hyphens replaced by underscores>/<relative path>`). After the closure conclusion, this module copies only `.sbpl` policy data files; Rust written by Openflow does not go into `src/codex/`.
- Upstream tests are copied with the files under test. Tests that cannot run because dependencies have excluded features are deleted, with the reason stated in `UPSTREAM.md`; do not keep them with `#[ignore]`.
- Do not copy anything on the specification's "do not copy" list. When a reference to one is encountered, handle it at the truncation point per the truncation table in `UPSTREAM.md`: delete the call, switch to an Openflow trait, or replace it with a constant.
- To compare against legacy behavior use `git show master:<path>`. Text streams use a scripted `ModelStream`; storage uses in-memory fake ports or temporary directories; no network access.
- Structured logs record only session and run IDs, byte counts, counts, durations and stable codes; command text and output do not reach `info` or above. i18n handoff follows [UI localization mapping](../../architecture/modules/ui.md#localization); this module returns only stable codes and model-visible text.
- Sandbox- and command-related tests run only on macOS, isolated with `#[cfg(target_os = "macos")]`; on other platforms these tests do not compile.

## 3. Dependency graph and parallel order

| Wave | Tasks | Prerequisites |
|---|---|---|
| 1 | AGX-1 scaffolding, closure conclusion and policy copy; AGX-2 contract increments | None |
| 2 | AGX-3 session records; AGX-4 model adaptation; AGX-5 sandbox and command parsing; AGX-6 patches and file port; AGX-7 context and compaction | AGX-1, AGX-2 |
| 3 | AGX-8 tool framework and built-in tools | AGX-5, AGX-6, AGX-7 |
| 4 | AGX-9 turn loop and runtime | AGX-3, AGX-4, AGX-7, AGX-8 |
| 5 | AGX-10 sub-agents and teams | AGX-9 |
| 6 | AGX-11 Openflow tools and mode migration | AGX-9, AGX-10 |
| 7 | AGX-12 cleanup and dependency edges; AGX-13 merge acceptance | AGX-11 |

Shared files are modified by only one task: `crates/agent/Cargo.toml`, the root `Cargo.lock`, `src/agent.rs` and `src/codex.rs` are declared in advance by AGX-1; other tasks only fill in their own directories and files and keep the crate buildable. `src/codex_tools.rs` is owned by AGX-8, and the multi-Agent tools in `src/builtin_tools.rs` are owned by AGX-10. The merger integrates by wave and runs final acceptance.

## 4. Final file tree

| File | Owning task and responsibility |
|---|---|
| `crates/agent/{Cargo.toml,LICENSE,NOTICE,UPSTREAM.md}`, `Cargo.lock`, `src/agent.rs`, `src/codex.rs` | AGX-1. Declarations, dependencies, licenses, source registration and closure conclusion |
| `src/codex/sandboxing/` | AGX-1/AGX-5. Seatbelt policy files; sandbox invocation is written by AGX-5 |
| `src/contracts.rs` | AGX-2. Incremental contracts |
| `src/session.rs`, `src/session_list.rs`, `tests/session_files.rs`, `tests/fixtures/sessions/` | AGX-3. Session record format, listing and fixtures |
| `src/model_client.rs`, `tests/model_client.rs` | AGX-4. Conversion between `ResponseItem` and `providers` |
| `src/sandbox.rs`, `src/codex/sandboxing/`, `tests/sandbox.rs` | AGX-5. Seatbelt invocation, command parsing and policies |
| `src/patch.rs`, `src/execution.rs`, `tests/patch.rs` | AGX-6. Patches, file port and `WorkspaceFiles` adaptation |
| `src/context.rs`, `tests/compaction.rs` | AGX-7. Context and local compaction (written by Openflow) |
| `src/codex_tools.rs`, `src/builtin_tools.rs`, `tests/tools.rs` | AGX-8. Tool framework plus command, patch, image, tool search and checklist tools |
| `src/runtime.rs`, `src/turn.rs`, `src/context.rs`, `tests/runtime.rs`, `tests/lifecycle.rs`, `tests/retry.rs` | AGX-9. Turn loop and Openflow-layer runtime (written by Openflow) |
| `src/team.rs`, `src/builtin_tools.rs`, `tests/team.rs` | AGX-10. Sub-agents and teams (written by Openflow) |
| `src/builtin_tools.rs`, `src/modes.rs`, `src/automation.rs`, `src/automation_tool.rs`, `src/temporary.rs`, `src/attachments.rs`, `src/mentions.rs`, `tests/{automation,temporary}.rs` | AGX-11. Openflow tools and modes |
| Replaced legacy files and legacy session fixtures, the session part of `tests/fixtures/README.md` | AGX-12. Cleanup |

## 5. Data flow

```
AppHandle → registered RunId → host binding → RunHandle::start
                                         ↓
SessionStore → record log → ResponseItem history → Thread turn
                                         ↓
                ModelClient (through ModelStream and providers) → stream events → AgentEvent
                                         ↓
              complete call batch → routing → approval (QuestionSink::approve) → sandbox / WorkspaceFiles / Tool
                                         ↓
                     SessionStore commits result → next request or terminal state
AutomationStore → durable claim → RunAdmission → same run entry point
```

## 6. Tasks

### AGX-1 Scaffolding, closure conclusion and policy copy

- **Purpose**　Fix the copy scope, dependencies and licenses so the remaining tasks only fill in their own directories. Without it, later tasks would each recompute the closure and contend over shared files.
- **Prerequisites**　None. Read [the specification's Codex sources](../../architecture/modules/agent.md#codex-source).
- **Files**　Modify `crates/agent/Cargo.toml`, the root `Cargo.lock`, `crates/agent/src/agent.rs`. Create `crates/agent/{LICENSE,NOTICE,UPSTREAM.md}`, `src/codex.rs`, and the three Seatbelt policy files under `src/codex/sandboxing/`.
- **Interfaces**　`src/codex.rs` declares the copied subtree. `UPSTREAM.md` contains the pinned revision, the copied file list (path, upstream path, status, change notes), the closure conclusion and the list of deleted tests.
- **Steps**
  1. Copy the Codex repository root `LICENSE` and `NOTICE` to `crates/agent/`.
  2. Compute the closure from `core/src/codex_thread.rs`, `core/src/tools/orchestrator.rs`, `core/src/tools/handlers/unified_exec/exec_command.rs`, `apply-patch/src/lib.rs`, `sandboxing/src/seatbelt.rs`, `core/src/agent/api.rs` and `core/src/compact.rs`. Conclusion: the closure covers 482 files in `core` (467 non-test files plus 15 test files), and 244 directly reference excluded crates; the turn loop cannot be truncated without pulling in `thread-store`, `rollout`, `history`, `exec-server`, `extension-api`, MCP, otel, config and similar functionality.
  3. Narrow the copy per the closure conclusion: copy only `sandboxing/src/seatbelt_base_policy.sbpl`, `seatbelt_network_policy.sbpl` and `seatbelt_preferences_policy.sbpl`, to `src/codex/sandboxing/`. The turn loop, tool framework, commands, patches, context compaction and sub-agents are written by Openflow. Write the closure conclusion into `UPSTREAM.md`.
  4. Declare the copied subtree in `src/codex.rs`; the sandbox invocation file is created by AGX-5.
  5. Add only the `process` and `io-util` features of `tokio` to dependencies; add no third-party crates.
- **Caveats and pitfalls**　Policy files keep upstream comments. Re-check `include_str!` paths when files move. The copied subtree contains only `.sbpl` data files and needs no lint allowance.
- **Tests**　`tests/sandbox.rs` covers the read/write and network restrictions of the copied policy files on macOS.
- **Logging**　No logging (only declarations and copying). **i18n**　None.
- **Codex source**　`codex-rs/sandboxing/src/seatbelt_*.sbpl`, status `verbatim`.
- **Completion criteria**　`cargo build -p agent --locked`, `cargo test -p agent --locked --lib -- sandbox patch` and `cargo fmt --check` exit 0; the file list in `UPSTREAM.md` corresponds one-to-one with the files under `src/codex/`.

### AGX-2 Contract increments

- **Purpose**　Fix the public boundaries of commands, patches, approvals and the execution environment, so `app` can develop in parallel against fake implementations.
- **Prerequisites**　None. Read [the specification's contracts](../../architecture/modules/agent.md#contracts).
- **Files**　Modify `crates/agent/src/contracts.rs`.
- **Interfaces**　Add `ApprovalRequest`, `CommandApproval`, `PatchApproval`, `ApprovalDecision`, `ExecutionHost`, `ExecutionRequest`, `ExecutionEnvironment`, `WorkspaceFiles`, `PatchFileView`; `QuestionSink::approve` (defaulting to `Denied`); `AgentDependencies::with_execution_host`; `AgentEvent::{Approval, CommandOutput, Patch, Checklist}`, `ChecklistItem { step, status }`, `ChecklistStatus` (`Pending`, `InProgress`, `Completed`); `AgentError` variants `SandboxUnavailable` (`agent.sandbox_unavailable`) and `ApprovalInvalid` (`agent.approval_invalid`), both mapping to `AppError`.
- **Steps**
  1. Add the types and traits in `contracts.rs` per the specification's code sketches, adding `#[non_exhaustive]` and constructors to public data types. The method set of `WorkspaceFiles` follows the read, write, metadata, create directory, delete, copy and list directory methods of `ExecutorFileSystem` in `codex-rs/file-system/src/lib.rs`, dropping sandbox context parameters and returning `AgentError`.
  2. Add stable codes and `AppError` conversions for the new error variants.
  3. Add the private `execution_host` field and its builder method to `AgentDependencies`, defaulting to `None`.
- **Caveats and pitfalls**　The default implementation of `QuestionSink::approve` must deny, never approve. Do not change existing fields or method signatures; existing `app` adapters must compile unchanged.
- **Tests**　In `contracts.rs`, cover the stable code strings of new error codes, the default denial of `approve`, and serde round-trips of new types.
- **Logging**　No logging. **i18n**　Add keys `error.agent.sandbox_unavailable` and `error.agent.approval_invalid`, with English "Commands cannot run in a sandbox on this system." and "This approval request is no longer valid.", and Chinese "此系统无法在沙箱中运行命令。" and "此审批请求已失效。", added by the `ui` work order.
- **Codex source**　`ExecutorFileSystem` in `codex-rs/file-system/src/lib.rs` (method set only).
- **Completion criteria**　`cargo build -p agent --locked` and `cargo test -p agent --locked --lib contracts` exit 0, and `cargo build -p app --locked` still exits 0.

### AGX-3 Session records

- **Purpose**　Implement the specification's session file format, so session read/write, listing, branching and history rewriting are all based on it.
- **Prerequisites**　AGX-1, AGX-2. Read [session files](../../architecture/modules/agent.md#session-files).
- **Files**　Modify `crates/agent/src/session.rs`, `src/session_list.rs`, `tests/session_files.rs`. Create `tests/fixtures/sessions/` (including `README.md`).
- **Interfaces**　`SessionDocument::parse(bytes: &[u8]) -> Result<SessionDocument, AgentError>`, `encode(&self) -> Result<Vec<u8>, AgentError>`, `project(&self) -> Projection` (effective records, context `ResponseItem` sequence, interface messages). Appending records, `rewind`, `delete` and `branch(entry_id)` return new document bytes.
- **Steps**
  1. In `session.rs`, parse the header and the four record categories, preserving unknown records and fields verbatim. When the header lacks `format`, has an ahead-of-time `version` or the first line is not a header, return `agent.session_invalid` and mark the document read-only.
  2. Implement projection: replay in order, handling `openflowRewind`, `openflowDeleted`, `openflowRetriedMessage` and the `replacement` of `compaction`.
  3. Implement creation, append, rename, branching (exclusively creating a new file whose header carries `parentSession`) and resend (appending `openflowRewind`). Write-back changes only appended lines and edited lines; all other lines stay byte-for-byte identical.
  4. In `session_list.rs`, keep a (file, revision) summary cache, and give files whose format cannot be recognized a `readonly` summary.
- **Caveats and pitfalls**　Record IDs are unique within a file and are never reused after generation. Do not open other directories based on the header's `cwd` or `parentSession`. Report `agent.session_write_conflict` on conflicts, `agent.session_not_found` when reading a missing session, and `agent.session_store_io` for ordinary IO failures.
- **Tests**　`session_files.rs`: round-trip and byte-for-byte preservation, unknown records, rewind and delete projection, compaction projection, branching to a new file, `master`-format files being read-only with unchanged bytes, empty sessions writing the header first, copied projects not opening the old `cwd`, revision conflicts. Fixtures are hand-written in `tests/fixtures/sessions/`, and `README.md` describes the purpose of each sample.
- **Logging**　Session open completion at `info` (file count and bytes), read duration at `debug`, failures recorded by the caller. **i18n**　Reuse existing session error code keys.
- **Codex source**　Not copied; an item is a subset of the message object defined by Openflow, with field semantics referencing `ResponseItem` in `codex-rs/protocol/src/models.rs`.
- **master source**　`master:apps/server/src/agent/runtime/sessions.ts` (read `getAgentTaskId`, history operations, session naming), keeping only behavior and not Pi's tree-shaped JSONL.
- **Completion criteria**　`cargo test -p agent --locked --test integration session_files::` exits 0.

### AGX-4 Model adaptation

- **Purpose**　Let the turn loop request models through `ModelStream` and `providers`, with all three protocols usable.
- **Prerequisites**　AGX-1, AGX-2. Read the [providers text contract](../../architecture/modules/providers.md#public-interface).
- **Files**　Implement `crates/agent/src/model_client.rs`, create `crates/agent/tests/model_client.rs`.
- **Interfaces**　`model_client::reasoning_replay(part, selection) -> Option<providers::ReasoningReplay>` filters returned thinking by provider, protocol and connection revision; `context::build_request` turns history, tool definitions, attachments and system instructions into `providers::TextRequest`; `turn::consume_turn` turns `providers::TextEvent` into turn state and `AgentEvent`.
- **Steps**
  1. In `context.rs`, implement request mapping: messages, returned thinking, tool calls and outputs, image and video blocks, tool schemas.
  2. In `turn.rs`, implement event mapping: text and thinking deltas carry block IDs, tool calls are cached by call ID and only emitted together when `Finished { reason: FinishReason::ToolCalls }` arrives and all are complete; filtered calls, truncation, unknown reasons and cancellation emit no calls.
  3. In `model_client.rs`, centralize the scope checks for returned thinking; map `providers::ProviderError`'s `retryable()` to turn retries.
- **Caveats and pitfalls**　Do not expose HTTP details beyond `providers` to the loop. Check returned thinking data against provider, protocol and connection revision per the specification, and omit it when they do not match.
- **Tests**　`model_client.rs`: a scripted `ModelStream` covering text, thinking, fragmented tool arguments for the three protocols, truncated batches not being dispatched, cancellation, retryable classification and replay scope.
- **Logging**　Request start and end at `debug`, recording only protocol, block count and duration. **i18n**　None.
- **Codex source**　Not copied; the call shape of `core/src/client*.rs` is adapted for reference only.
- **Completion criteria**　`cargo test -p agent --locked --test integration model_client::` exits 0.

### AGX-5 Sandbox and command parsing

- **Purpose**　Obtain the macOS Seatbelt sandbox and command safety decisions, supporting Apple silicon and Intel.
- **Prerequisites**　AGX-1, AGX-2. Read [command execution and sandbox](../../architecture/modules/agent.md#command-execution-and-sandbox).
- **Files**　Create `crates/agent/src/sandbox.rs`, fill `src/codex/sandboxing/` (policy files already copied by AGX-1), create `tests/sandbox.rs`.
- **Interfaces**　`SandboxPolicy` (`ReadOnly`, `WorkspaceWrite`); `build_profile(policy, environment) -> String`; `run(CommandRequest, environment, cancel) -> Result<CommandResult, SandboxError>`; fixed path `/usr/bin/sandbox-exec`. `tests/sandbox.rs` calls `sandbox-exec` directly to verify policy files.
- **Steps**
  1. Load the three policy files with `include_str!` and concatenate read-only, workspace-write, protected-path and network-deny rules; normalize paths first to avoid `/var` and `/private/var` mismatches.
  2. Start `/usr/bin/sandbox-exec -p <profile> -- <argv>` with `tokio::process`, setting the working directory, filtering sensitive environment variables and creating a process group.
  3. On cancellation or timeout, send `SIGKILL` to the whole process group and wait for cleanup; truncate output by character limit.
  4. In `tests/sandbox.rs`, use temporary directories to verify writes inside the root, writes outside the root, protected paths, read-only and network.
- **Caveats and pitfalls**　Do not write `unsafe` in Openflow files; terminate process groups with `/bin/kill`. The protected path list comes from `ExecutionEnvironment`; do not hard-code canvas files. On non-macOS return `SandboxUnavailable`.
- **Tests**　`sandbox.rs` (macOS only): writes inside the root succeed; writes outside the root are denied; writes under `protected_paths` are denied; any write under `ReadOnly` is denied; network connections are denied. Unit tests in `sandbox` cover profiles, cancellation and sensitive environment filtering.
- **Logging**　Sandbox selection and denials at `debug`, recording only sandbox type, exit category and duration. **i18n**　None.
- **Codex source**　`codex-rs/sandboxing/src/seatbelt*.sbpl` (already copied, AGX-1); `sandboxing/src/seatbelt.rs` and `shell-command/` are behavior references only; sandbox invocation and known safety decisions are written by this task.
- **Completion criteria**　`cargo test -p agent --locked --lib -- sandbox` and `cargo test -p agent --locked --test integration sandbox::` exit 0 on macOS.

### AGX-6 Patches and file port

- **Purpose**　Make `apply_patch` write files only through `WorkspaceFiles`, so patch writes still go through `workspace`.
- **Prerequisites**　AGX-1, AGX-2.
- **Files**　Create `crates/agent/src/patch.rs`, implement `crates/agent/src/execution.rs`, create `tests/patch.rs`.
- **Interfaces**　`apply_patch::parse(&str) -> Result<Patch, AgentError>`; `Patch::apply(&SandboxedFiles)`; `Patch::views() -> Vec<PatchFileView>`. `SandboxedFiles` in `execution.rs` wraps `Arc<dyn WorkspaceFiles>` and `ExecutionEnvironment`, validating the root component by component and rejecting protected paths.
- **Steps**
  1. Implement parsing of `*** Begin Patch`, `*** Add File:`, `*** Update File:`, `*** Delete File:`, `*** Move to:`, `@@` and `+`/`-`/space lines.
  2. In `execution.rs`, implement the wrapper: validate each path component by component, reject paths outside the root and protected paths, and delegate writes to `WorkspaceFiles`.
  3. Cover patches with in-memory `WorkspaceFiles` fakes in the test module of `apply_patch.rs` and in `tests/patch.rs`.
- **Caveats and pitfalls**　Multi-file patches are applied in order; on failure, already applied parts are kept and reported through the `Patch` event. Deletion applies to files only, never recursive directory deletion. Symbolic links are rejected by the `WorkspaceFiles` adapter.
- **Tests**　`patch.rs`: add, modify, delete, move; paths outside the root and protected paths rejected; revision conflicts leave the original file unchanged.
- **Logging**　Patch application at `info` (file count, added and removed lines, duration; no paths or content). **i18n**　None.
- **Codex source**　The patch syntax in `apply-patch/src/parser.rs` and `apply-patch/src/lib.rs` is a behavior reference only; parsing and application are written by this task, with writes going through `WorkspaceFiles`.
- **Completion criteria**　`cargo test -p agent --locked --lib -- patch` and `cargo test -p agent --locked --test integration patch::` exit 0.

### AGX-7 Context and compaction

- **Purpose**　Obtain history management and local compaction, and write compaction results as `compaction` records.
- **Prerequisites**　AGX-1, AGX-2. Read [a conversation turn](../../architecture/modules/agent.md#one-conversation-turn).
- **Files**　Modify the compaction path in `crates/agent/src/context.rs` and `crates/agent/src/runtime.rs`, create `tests/compaction.rs`.
- **Interfaces**　`build_request` projects history, mentions and attachments; `maybe_compact` and `compact_run` generate summaries and append `compaction` records; token estimates and context windows come from `ModelSelection`.
- **Steps**
  1. The context projection replaces earlier entries with the `replacement` of the most recent `compaction`, preserving interface history.
  2. Summary requests go through `ModelStream`; when the summary is empty, fails or is cancelled, keep the original context.
  3. Measure token estimate bias with a Chinese long-conversation fixture, increase the character estimate when it undercounts, and record it in `UPSTREAM.md`.
- **Caveats and pitfalls**　An empty history returns `agent.nothing_to_compact`. Compaction does not delete history, only appends records.
- **Tests**　`compaction.rs`: trigger points, replaced history shape, summary failure and cancellation, projection of `compaction` records, bias on Chinese long conversations.
- **Logging**　Compaction start and end at `info` (tokens before and after, duration). **i18n**　Reuse `agent.compaction_failed` and `agent.nothing_to_compact`.
- **Codex source**　Not copied; context projection and compaction are written by Openflow, with token estimation referencing `compact_token_budget.rs`.
- **Completion criteria**　`cargo test -p agent --locked --lib -- compaction` and `cargo test -p agent --locked --test integration compaction::` exit 0.

### AGX-8 Tool framework and built-in tools

- **Purpose**　Obtain the registry, routing, parallel scheduling, approvals, and the command, patch, image, tool search and checklist tools.
- **Prerequisites**　AGX-5, AGX-6, AGX-7. Read [approvals](../../architecture/modules/agent.md#approval) and [run assembly](../../architecture/modules/agent.md#run-assembly-and-tool-scopes).
- **Files**　Create `crates/agent/src/codex_tools.rs`, modify tool registration in `crates/agent/src/builtin_tools.rs` and `crates/agent/src/runtime.rs`, create `tests/tools.rs`.
- **Interfaces**　`exec_command`, `write_stdin`, `apply_patch`, `view_image`, `tool_search` and `update_plan` implement `Tool`. `ToolDefinition::execution_mode` decides parallel versus sequential. Approvals go through `QuestionSink::approve`, whose decision allows only `Approved`, `Denied` and `Abort`, without "approve for this session" or prefix approvals.
- **Steps**
  1. In `codex_tools.rs`, implement the command, patch, image, tool search and checklist tools; commands are registered only on macOS and only when an `ExecutionHost` exists.
  2. Bridge approval requests to `ApprovalRequest`; an escape retry after a sandbox denial requires a new approval with `unsandboxed: true`.
  3. Register built-in tools per the scope table: `Scheduled` commands are fixed to the read-only sandbox with no approval, and patches are allowed only inside the workspace root.
  4. Emit `CommandOutput` after command execution and `Patch` before and after patches.
  5. Emit `Checklist` after a successful `update_plan`; return a tool error in plan mode.
- **Caveats and pitfalls**　Cancellation must terminate the whole process group. Duplicate-name checks apply to built-in and host tools alike and report `agent.tool_duplicate`.
- **Tests**　`tools.rs`: approval approve, deny, abort and cancel; a late reply returns `agent.approval_invalid`; `Scheduled` never requests approval; known-safe commands skip approval; output truncation; parallel versus sequential; plan mode reduced to read-only; duplicate host tool names; `update_plan` events, rebuilding the latest checklist from history after re-subscription, and plan-mode rejection.
- **Logging**　Tool start and end at `debug` (call ID, tool name, duration, exit category), approval requests and decisions at `info` (only IDs and decision categories). **i18n**　Reuse the keys from AGX-2.
- **Codex source**　Not copied; tool registration, routing, parallel scheduling, commands, patches, images, tool search and the checklist are written by Openflow, with behavior referencing `core/src/tools/` and `core/src/unified_exec/`.
- **Completion criteria**　`cargo test -p agent --locked --lib -- codex_tools` and `cargo test -p agent --locked --test integration tools::` exit 0.

### AGX-9 Turn loop and runtime

- **Purpose**　Rewrite `AgentRuntime` on top of Openflow's `turn.rs` turn loop, driving sessions, queues, cancellation and subscriptions.
- **Prerequisites**　AGX-3, AGX-4, AGX-7, AGX-8. Read [a conversation turn](../../architecture/modules/agent.md#one-conversation-turn) and [queues and cancellation](../../architecture/modules/agent.md#queues-and-cancellation).
- **Files**　Rewrite `src/runtime.rs`, `src/turn.rs`, `src/context.rs`; modify `tests/runtime.rs`, `tests/lifecycle.rs`, `tests/retry.rs`.
- **Interfaces**　The public methods and events of `AgentRuntime` are unchanged. `runtime.rs` projects Thread events into `AgentEvent`, hands the `steering` and `followUp` of Openflow queues to the turn input injection points, and hands records to the session record adaptation of AGX-3.
- **Steps**
  1. The turn loop keeps `turn.rs`'s handling of text, thinking, tool calls, retries and finish reasons; add `Prepared`, a unique terminal state and `ResultUnknown` per the specification.
  2. In `runtime.rs`, implement run preparation, queues, cancellation, snapshot subscription (`ResyncRequired`) and run release.
  3. Migrate the original conversation loop tests to the new implementation, keeping the assertions.
- **Caveats and pitfalls**　Subscription waits, the network, tools and disk IO all release the state lock. Do not drive the run lifecycle by subscriber count. When an existing call record lacks a result, reopening projects only the pending-verification state.
- **Tests**　`runtime.rs`, `lifecycle.rs`, `retry.rs`: blocking and cancellation before start, terminal state observable after the handle is dropped, long thinking, complete and truncated calls, record-save failure after a successful change, no automatic dispatch on reopen, parallel versus sequential, serial questions, retry fragment replacement and hiding, `steering`/`followUp` injection points, retrieval after cancellation, re-subscription.
- **Logging**　Run start, cancellation and terminal state at `info` with durations, retries and recovery at `debug`; each run opens a span carrying `run_id` and `session_id`. **i18n**　Follow the Agent stable error codes.
- **Codex source**　Not copied; the turn loop, retries, session commits and subscriptions are written by Openflow, with behavior referencing `core/src/codex_thread.rs` and `core/src/tasks/`.
- **master source**　`master:apps/server/src/agent/runtime/sessions.ts` (queues, cancellation, run registration), `types.ts` (`AgentEvent`). Keep event names, fields and queue semantics; discard the HTTP shell and multi-tenancy.
- **Completion criteria**　`cargo test -p agent --locked --test integration -- runtime:: lifecycle:: retry::` and `cargo test -p agent --locked --lib -- session turn` exit 0.

### AGX-10 Sub-agents and teams

- **Purpose**　Implement the multi-agent v2 tool set and make team members run as Agent roles.
- **Prerequisites**　AGX-3, AGX-8, AGX-9. Read [teams and sub-agents](../../architecture/modules/agent.md#teams-and-subagents).
- **Files**　Modify tool registration in `crates/agent/src/builtin_tools.rs` and `crates/agent/src/runtime.rs`, modify `src/team.rs`, `tests/team.rs`.
- **Interfaces**　`spawn_agent` with `task`, `team`, `taskId` and `contextId`; `send_message`, `followup_task`, `wait_agent`, `interrupt_agent`, `stop_agent` and `list_agents`; child runs are registered through `RunAdmission`; remote teams go through `RemoteTeamPort`; `report` is available in the `Child` scope.
- **Steps**
  1. In `builtin_tools.rs`, implement the seven tools, following the existing limits on child sessions, mailboxes, spawn counts and depth.
  2. In `team.rs`, map `TeamDefinition` members to roles and implement `delegate`, `teamResources` and `requestInput`.
  3. Write child sessions and mailbox messages as the records defined by AGX-3; `inputRequired` pauses subsequent operations in the same batch.
- **Caveats and pitfalls**　Child session identity is proven jointly by the authorized workspace, the parent session record and child session metadata; reject when missing or inconsistent. Child runs inherit and may only narrow the parent's permissions; cancellation propagates along the parent-child relationship. Legacy `subAgent`, `listAgents` and `sendAgentMessage` records are displayed read-only and not registered.
- **Tests**　`team.rs`: concurrent spawning and waiting, delegation authorization, reporting, mailbox message round-trips, remote team `inputRequired` continuation, denying authorization when a session is corrupt, usage merged once per run ID, and read-only display of legacy `subAgent` records.
- **Logging**　Parent and child run IDs, states and durations at `info`; authorization denials log stable codes. **i18n**　Follow the stable codes for teams and sub-agents.
- **Codex source**　Not copied; sub-agent tools, mailboxes, waiting and interruption are written by Openflow, with behavior referencing `core/src/agent/` and `multi_agents_v2`.
- **master source**　`master:apps/server/src/agent/runtime/subAgent.ts`, `delegation.ts`. Keep the semantics of team members, delegation authorization and remote team continuation; discard the `subAgent tasks[]` tool shape.
- **Completion criteria**　`cargo test -p agent --locked --test integration team::` and `cargo test -p agent --locked --lib -- team` exit 0.

### AGX-11 Openflow tools and mode migration

- **Purpose**　Migrate plans, goals, memory, automation management, temporary sessions, attachments and mentions to the new loop with unchanged behavior.
- **Prerequisites**　AGX-9, AGX-10. Read [plans, goals and teams](../../architecture/modules/agent.md#plans-goals-and-teams), [automation scheduling](../../architecture/modules/agent.md#automation-scheduling-claiming-and-recovery) and [temporary sessions](../../architecture/modules/agent.md#temporary-sessions).
- **Files**　Modify `crates/agent/src/{builtin_tools,modes,automation,automation_tool,temporary,attachments,mentions}.rs`, `tests/{automation,temporary}.rs`.
- **Interfaces**　`exit_plan_mode`, the goal tools, `memory`, `report` and `manageAutomation` are implemented as dynamic tools in the copied framework; plan mode lowers the command sandbox and rejects `apply_patch`. `validate_mentions(content, mentions)` is public and applies the mention rules without side effects.
- **Steps**
  1. In `builtin_tools.rs` and `modes.rs`, convert the original tools to the new tool interface.
  2. In `automation.rs` and `temporary.rs`, start runs through the new run entry point, leaving lease and claim logic unchanged.
  3. Keep the original test assertions, changing only the assembly.
- **Caveats and pitfalls**　The `Scheduled` tool set follows the specification's table. Plan-mode restrictions are enforced uniformly at the scheduling entry point and inherited by child runs.
- **Tests**　Tests inside `automation.rs`, `temporary.rs`, `modes.rs` and `builtin_tools.rs` keep passing, with added cases for read-only commands and rejected patches in plan mode.
- **Logging**　Follow the original events. **i18n**　Follow the original stable codes.
- **Codex source**　None.
- **master source**　`master:apps/server/src/agent/runtime/plan.ts`, `goal.ts`, `automations.ts`. Behavior unchanged; only the tool interface and launch entry point change.
- **Completion criteria**　`cargo test -p agent --locked --test integration -- automation:: temporary::` and `cargo test -p agent --locked --lib -- modes builtin_tools` exit 0.

### AGX-12 Cleanup and dependency edges

- **Purpose**　Delete the replaced legacy implementation and legacy session fixtures, and confirm that dependency edges match the copied list.
- **Prerequisites**　AGX-11.
- **Files**　Delete `crates/agent/tests/fixtures/session-v1.jsonl`, `session-v2.jsonl` and `session-v3.jsonl`, modify `tests/fixtures/README.md` to drop the session part, delete legacy source files that are no longer referenced, modify `UPSTREAM.md`.
- **Steps**　After deletion, run `cargo build -p agent --locked` to find remaining references; check `UPSTREAM.md` against `src/codex/` one by one; check dependency edges with `cargo metadata`.
- **Caveats and pitfalls**　Do not delete `agent-automations.json` or its description.
- **Tests**　The full `cargo test -p agent --locked`.
- **Logging**　None. **i18n**　None.
- **Codex source**　None.
- **Completion criteria**　`cargo clippy -p agent --locked --all-targets -- --deny warnings` and `cargo metadata --locked --no-deps --format-version 1` exit 0, and `agent`'s internal dependencies are only `logging`, `providers` and `types`.

### AGX-13 Merge acceptance and host handoff

- **Purpose**　Confirm that dual architectures, approvals, the sandbox and host ports work through the normal entry points.
- **Prerequisites**　AGX-12.
- **Files**　No new source files. Cross-module gaps are handled by the corresponding module owner.
- **Steps**
  1. On Apple silicon, run `cargo test -p agent --locked`, then run `rustup target add x86_64-apple-darwin` and `cargo test -p agent --locked --target x86_64-apple-darwin` (Rosetta required).
  2. Check the specification's acceptance list item by item and record platform evidence that is not yet available.
  3. `app`'s integration acceptance uses real session storage, registered canvas tools, an `ExecutionHost` and task snapshots, with a local fake provider for the model, and is owned by the [app work order](app.md#8-provider-and-agent-assembly).
- **Tests**　The specification's acceptance items.
- **Logging**　None. **i18n**　Record the error code mapping at delivery.
- **Codex source**　None.
- **Completion criteria**　The section 7 commands exit 0, and `cargo test -p agent --locked` exits 0 for both targets.

## 7. Final acceptance

```sh
cargo fmt --check
cargo build -p agent --locked
cargo clippy -p agent --locked --all-targets -- --deny warnings
cargo test -p agent --locked
cargo test -p agent --locked --target x86_64-apple-darwin
cargo metadata --locked --no-deps --format-version 1
git diff --check
```

All commands exit 0. Check `agent`'s public contract, the one-to-one correspondence between `UPSTREAM.md` and `src/codex/`, that the pinned revision matches the specification, and the external dependencies and data write ports. Completion criteria mapping: contract-code consistency is proven by AGX-2 and AGX-3 tests; cancellation, failure and progress paths are proven by AGX-8, AGX-9 and AGX-10 tests; platform evidence is recorded by AGX-13.

## 8. Open questions

See [the specification's open questions](../../architecture/modules/agent.md#open-questions).
