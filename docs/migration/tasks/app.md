# Executable work order for app

## 1. Overview

`app` holds the project lease and the sessions of open canvases. This work order implements headless open, edit, undo, save, reload and close, reusing the workspace write and canvas data interfaces. Public signatures, errors and behavior follow the [app module specification](../../architecture/modules/app.md).

This work order records the implementation steps delivered before the semantic cutover. Task 5A in the [project-model implementation plan](../../architecture/modules/project-model.md#implementation-plan) replaces the legacy open-in-place and per-canvas save paths with project transactions: the application refuses legacy projects and canvases before any write, and the built-in AI migration guide moves legacy content into a new project. Current compatibility rules are in [MIGRATION_PLAN §4](../MIGRATION_PLAN.md#4-data-compatibility-and-performance-acceptance).

## 2. Implementation conventions

- Work in a separate worktree. Modify only the files listed for the corresponding task, and keep the module specification consistent with `src/contracts.rs`.
- Reuse the Tokio and test dependencies already in the repository. Implementation files carry no comments; avoid `unwrap`, `panic!` and `unsafe`. Write user files through `workspace`.
- Follow the [Rust conventions](../../../crates/AGENTS.md) and the [migration dependency rules](../AGENTS.md). Apply code-review-skill to the final diff, fix the issues it finds, then run the §7 commands.

## 3. Dependency graph and parallel order

| Wave | Task | Prerequisites and ownership |
|---|---|---|
| 1 | T1 contracts, T2 workspace validation | T1 writes the `app` specification and the work order. T2 is owned by the `workspace` owner, who settles the interface in its own specification first. |
| 2 | T3 save chain, T4 integration tests | After T1 completes these can run in parallel on separate files. T3 references T2's signatures, and T4 is written against T1's public contract. |
| 3 | T5 merge acceptance | After T2–T4 complete, the `app` owner syncs the root lock file, reviews the interface and runs acceptance. |

## 4. Files

| File | Responsibility |
|---|---|
| `docs/architecture/modules/app.md`, `docs/migration/tasks/app.md`, `docs/migration/tasks/README.md` | Public contract, work order and index |
| `crates/app/Cargo.toml`, `Cargo.lock` | Wire in dependencies and pin the resolution result |
| `crates/app/src/contracts.rs` | Application public data, events and related business re-exports |
| `crates/app/src/app.rs`, `crates/app/src/project.rs`, `crates/app/src/save.rs` | Lifecycle, project sessions and canvas saving |
| `crates/app/tests/save_chain.rs` | Headless integration tests for old-data round trips and save behavior |
| `crates/workspace/src/files.rs`, `crates/workspace/src/settings.rs` | Validated writes that bind directory-entry identity, and clearing the current project registration |
| `crates/workspace/tests/`, `docs/architecture/modules/workspace.md` | Workspace validation and its public contract |

## 5. Data flow

```text
caller → AppHandle → CanvasSession → snapshot with edit revision
                                         ↓
                   WorkspaceEntryKey + FileRevision + bytes
                           ↓
                 Workspace validates and publishes → app records the result → AppEvent
```

## 6. Tasks

### T1 Confirm the contract

- **Purpose** Settle the entry points delivered by this work order together with the rest of the business interface.
- **Prerequisites** Read `scheduleCanvasSave`, `saveCanvas` and `flushCanvasSave` in `master:apps/web/src/pages/workspace/panels/canvas/index.vue`, `flushSave` and the leave guard in `master:apps/web/src/pages/workspace/index.vue`, `useWorkspaceStore` in `master:apps/web/src/stores/workspace.ts`, and the `expectedRevision` comparison in `master:apps/server/src/routes/workspaces/files/write.ts`.
- **Files** Modify `docs/architecture/modules/app.md`; add this work order and update `docs/migration/tasks/README.md`.
- **Interfaces** See [Public API](../../architecture/modules/app.md#provided). Confirm that `CanvasId` is an in-process session identifier and that `WorkspacePath` is the relative path used by persistent data.
- **Steps** Record the 500 ms trailing save, saving before switching projects, in-place compatibility with old settings, and content revision comparison. Define a failed close as keeping the project and the edits and returning the original error.
- **Caveats** A successful save confirms only the revision of that submission. Log structure and i18n codes are defined in the specification, and tests compare states and stable codes directly.
- **Tests and completion criteria** Check the specification item by item against the previous version's source, then run `git diff --check`.

### T2 Bind saving to directory entries

- **Purpose** Even when a file with the same name and exactly the same bytes exists in another directory, an old canvas must not mistakenly write to the replaced directory entry.
- **Prerequisites** The existing contracts of `Workspace::read`, `WorkspaceEntryKey`, `WriteMode` and `ProjectRegistry`.
- **Files** Modify `crates/workspace/src/files.rs`, `crates/workspace/src/settings.rs`, the existing workspace integration tests and the module specification. Owned by the workspace owner.
- **Interfaces** `FileContent::path(&self) -> &WorkspacePath`, `Workspace::write_checked(&self, path: &WorkspacePath, bytes: &[u8], mode: WriteMode, expected_entry: &WorkspaceEntryKey) -> Result<FileRevision, WorkspaceError>`, `ProjectRegistry::clear_current(&self, root: &Path) -> Result<(), WorkspaceError>`.
- **Steps** Return the canonical path from the read snapshot. A write that carries a directory entry key validates identity and the original content revision inside the workspace, and an entry mismatch returns a conflict. Clearing the current project uses the existing settings write lock and clears only the current record matching the passed root path, preserving recent projects, scenes and unknown fields.
- **Caveats** Keep the existing `write` behavior. The existing structured write log records the publication result, and the caller presents `workspace.revision_conflict` or the mapped `app.conflict`.
- **Tests and completion criteria** `cargo test -p workspace --locked` passes, covering parent-directory replacement with identical content, directory entry aliases and preservation of registration fields.

### T3 Implement application state and saving

- **Purpose** Provide project sessions, retryable close and subscribable save state.
- **Prerequisites** The public signatures from T1 and the directory entry validation entry points from T2.
- **Files** Modify `crates/app/src/app.rs`, `crates/app/src/contracts.rs` and `crates/app/Cargo.toml`; add the private modules `crates/app/src/project.rs` and `crates/app/src/save.rs`.
- **Interfaces** Use `App`, `AppHandle`, `CanvasView`, `SaveResolution` and the events from the [Public API](../../architecture/modules/app.md#provided). Reload publishes `CanvasReloaded { previous, canvas }` with the new session ID.
- **Steps** Merge project aliases by directory identity. Acquire the lease of the candidate project, stop accepting write commands for the old project and wait for saving to finish, and switch only after registration succeeds. Index open canvases by `WorkspaceEntryKey` and reuse `CanvasSession`. Dispatch writes for the same canvas serially, and repeated edits during a write update only the latest pending-save state. The watcher re-check compares state after that file's write completes, and drops old notifications once the project has switched. Snapshot reads, event sequence numbers and subscription registration happen within the same observation boundary.
- **Caveats** Dispatched writes are still awaited after the caller stops waiting. Confirmed rebuilding of a missing target uses `CreateNew`. Verify the local edit revision before a reload succeeds. Overwrite performs a conditional write only against the previously observed disk revision. Log `info` on open and close and `warn` on conflicts, using error codes and structured state, avoiding file content and full paths. i18n is handled by the caller with the specification's stable codes.
- **Tests and completion criteria** `cargo build -p app --locked` and the T4 integration tests pass.

### T4 Cover old data, races and failed close

- **Purpose** Verify that, when called through the normal entry points, old formats and user edits survive saving and closing intact.
- **Prerequisites** The `AppHandle` interface from T1. Read the redacted samples in `crates/canvas/tests/fixtures/legacy-canvas.json` and `crates/workspace/tests/fixtures/legacy-settings.json`.
- **Files** Add `crates/app/tests/save_chain.rs` and reuse the existing samples. Use a pausable Tokio clock and controlled write ordering in `app`'s private tests.
- **Steps** Cover opening an old project, modifying by command, undo, save and reopen. Use the controlled clock to check the 500 ms trailing edge and updates during a write. Cover external replacement, deletion, save-as, editing after confirmation, old canvas IDs, lagging subscriptions, watcher degradation and retrying a failed save.
- **Caveats** Use temporary directories and assert disk content, unsaved state and stable error codes. Real initialization of the logging lifecycle uses a separate process. The tests themselves add no business logging or copy.
- **Tests and completion criteria** `cargo test -p app --locked` passes.

### T5 Review

- **Purpose** Verify the cross-module contract, dependencies and filesystem behavior.
- **Prerequisites** T2–T4 complete.
- **Files** The root `Cargo.lock` changes only for this work's dependency edges; review the diff of the whole worktree.
- **Steps** Compare the module specification with the public implementation. Review per code-review-skill, focusing on close and in-flight writes, directory entry validation, subscription boundaries, data compatibility and error handling.
- **Tests and completion criteria** All §7 commands pass, and the platforms actually verified and the skipped items are recorded.

## 7. Final acceptance

```sh
cargo fmt --check
cargo build -p app --locked
cargo clippy -p app -p workspace --locked --all-targets -- --deny warnings
cargo test -p app --locked
cargo test -p workspace --locked
cargo metadata --locked --no-deps --format-version 1
git diff --check
```

Every command exits with 0. The local dependencies of `app` in this work order are `logging`, `types`, `workspace` and `canvas`. There is no GPUI dependency.

## 8. Provider and Agent assembly

This batch is executed by the `app` owner after [providers](providers.md) and [agent](agent.md) pass their own acceptance. The conventions of §2 apply. Use only dependencies that have passed the acceptance of both work orders. The public interface follows the [app specification](../../architecture/modules/app.md#provided).

**File ownership.** `crates/app/src/{app,contracts,adapters}.rs`, `crates/app/Cargo.toml` and the root `Cargo.lock` are edited only by the `APP-1` scaffolding task of the [remediation work order](remediation.md): it pre-declares every module and public type used by this section and the [connectors work order](connectors.md#t7-application-assembly-and-headless-acceptance), and creates each port adapter as a compilable stub at `crates/app/src/adapters/<port>.rs`. I1–I3 and connectors T7 fill only their own listed adapter files and tests, and must not modify shared files.

**Prerequisite checklist.** Before I2 starts, the following must exist: `agent`'s per-run `ToolProvider`, `ModelResolver`, `ExecutionHost`, `QuestionSink::approve`, remote team ports and `close_session` (per the contract accepted by the [agent work order](agent.md)); `providers::TextClient`; `workspace`'s settings revision and `set_if`; `app`'s runtime bridge and `CanvasSlot` (`APP-2`); and the task center from I1 in this section.

### I1 Wire in application tasks and approvals

- **Purpose** Give Agent runs and media generation the same task lifecycle, and ensure that a user reply affects only the operation it belongs to.
- **Prerequisites** The terminal-state, cancellation and event contracts of both modules, and the snapshot and subscription boundaries from T3. Check the `AgentCommand` and `AgentPatch` variants in the [app specification](../../architecture/modules/app.md#connector-grants-and-approvals).
- **Files** Create (fill the scaffolding stubs) `crates/app/src/tasks.rs` and `crates/app/tests/task_integration.rs`. Do not modify shared files.
- **Interfaces** Implement `AppHandle::{task,cancel,answer_question,answer_approval}` and `AppSnapshot::{tasks,pending_questions,pending_approvals}`.
- **Steps** Register a task before consuming business events. Notify subscribers only after a question or approval is registered. Verify the project, run and request ID, and remove pending entries atomically at the end. `answer_approval` accepts only approve, deny and abort for Agent approvals, and returns `agent.approval_invalid` when the request has expired. A terminal state is readable through a new subscription after it is committed. Logging records task IDs and terminal-state categories. Localization is derived from `AppError` stable codes and task states.
- **Tests and completion criteria** `cargo test -p app --locked --test integration task_integration::` passes. Cover cancellation racing with success, lagging re-subscription, duplicate replies and stale replies across a project switch. After the same `TaskId` is resumed, the old handle keeps the original execution's terminal state, and stale cancellation and late events do not affect the new execution.

### I2 Assemble Agent sessions and tools

- **Purpose** Put a run into the joint scope of project, session and task, so that canvas operations go through the existing editing and saving mechanisms.
- **Prerequisites** I1, the `agent` run and storage ports, and the `providers` text client. Check `createCanvasContext` and `finishCanvasCall` in `master:apps/server/src/agent/bridge/canvas.ts` and `createQuestionContext` and `answerQuestion` in `bridge/question.ts`, keeping call ownership and waiting behavior.
- **Files** Fill the scaffolding stubs `crates/app/src/adapters/{session_store,attachment_store,skill_catalog,team_catalog,automation_store,clock,question_sink,execution_host,model_resolver,model_stream,run_admission,canvas_tools,tool_provider}.rs`, and create `crates/app/tests/agent_integration.rs`. Do not modify shared files or `Cargo.toml`.
- **Interfaces** Implement `AppHandle::{open_agent_session,subscribe_agent_session,send_agent_message,apply_agent_command}` (method bodies go in `impl AppHandle` blocks in the adapter files), the host ports defined by `agent` (including `QuestionSink::approve` and the macOS-only `ExecutionHost` and `WorkspaceFiles`, see the [app specification](../../architecture/modules/app.md#agent-assembly)), `ModelResolver`, the per-run `ToolProvider` (aggregating canvas, workspace files (`read`, `ls`, `find`, `grep`, plus `write` and `edit` in non-read-only mode), media tools, with connectors (including the three MCP resource tools) and plugin tools supplied by their own tasks) and the model stream adapter for the real `TextClient`. Plain-text attachments are read by `app` (at most 400 000 bytes, 100 000 characters, BOM removed, illegal UTF-8 rejected) and then embedded in the user message. Use the existing `AppHandle::undo` and the save interface.
- **Steps** Obtain the pending handle, then bind project, session, canvas and run, and only then start the model stream. Host ports use `workspace` to validate paths, file identity and write revisions. Canvas calls are submitted after the application queue re-checks authorization. `execution_host.rs` computes protected paths (`.agent/` and all canvas files) from the canvas list of the current project at each run; `WorkspaceFiles` writes go through `workspace`'s atomic publication and revision comparison; `Scheduled` runs register no approvals; after a command ends, compare open canvases once for external changes. Switching projects or quitting the application cancels the associated runs and pending requests. Automation holds the data root lease in a separate namespace until finishing. Logging records only tasks, session identifiers and result categories. Localization reuses the module's stable codes.
- **Tests and completion criteria** `cargo test -p app --locked --test integration agent_integration::` passes. Using local streaming responses and a temporary old project, verify that neither sending nor start-class commands issue a model request before binding, thinking, canvas modification, undo, save and reopen, model streaming and cancelling a pending answer, subscription recovery, disk write conflicts, late calls and the scheduling lease. On macOS also test the three replies for command and patch approvals, cancellation and project switching invalidating approvals, rejection of writes outside the sandbox and to protected paths, the external change notice after a command modifies files, and the absence of a notice for patch writes; session files written by `master` are read-only in the list and opening them returns `agent.session_invalid`.

### I3 Assemble media tasks and recovery

- **Purpose** Let the user continue querying the original task or finish attaching artifacts after an application restart, avoiding paying twice for the same task.
- **Prerequisites** I1, the dependency adjustments from I2, the `providers` registry and its checkpoint contract. Check `generateMedia` and `isMediaNotSubmitted` in `master:apps/server/src/utils/media/generation.ts` and the task states and recovery paths in `tasks.ts`.
- **Files** Fill the scaffolding stubs `crates/app/src/media_generation.rs` and `crates/app/src/adapters/{task_checkpoint_sink,media_provider_plugin}.rs`, and create `crates/app/tests/media_integration.rs` and `crates/app/tests/fixtures/legacy-media-task.json`. Do not modify shared files.
- **Interfaces** Implement `AppHandle::{generate,resume_generation}` and `providers::TaskCheckpointSink`. Attach the available built-in, template and Wasm adapters through the registry.
- **Steps** Register the task while holding the project lease and create the native record exclusively, then submit per the checkpoint contract. Merge concurrent resumes by `TaskId`, verify existing artifacts and pass the verified index to the provider layer. When reading a checkpoint, verify the workspace, the adapter and a valid provider connection, reuse verifiable artifacts, and merge missing results by index. Record the original and target references before attaching, and publish success only after the canvas has been saved. Logging records stages, task IDs and stable codes. The sanitized `AppError` provides localization input for the interface.
- **Tests and completion criteria** `cargo test -p app --locked --test media_integration` passes. Use a redacted v1 sample to verify compatible recovery and preservation of original files. Verify concurrent resumes and project switching, a timeout after submission, checkpoint write failure, only part of the index being valid, terminal-state write failure after a canvas save, and the user modifying the original reference. Count fake provider submissions and queries; confirm there is no historical query when the connection changed but the old marker is still present, that the original connection can still be resumed after a restart and after modifying unrelated settings, that complete local artifacts do not depend on the provider being online, and that a saved attachment is confirmed only once.

### Overall acceptance

```sh
cargo fmt --check
cargo build -p app --locked
cargo clippy -p app --locked --all-targets -- --deny warnings
cargo test -p app --locked
cargo metadata --locked --no-deps --format-version 1
git diff --check
```

The existing save chain of the application and the three new integration tests all pass. Verify `app`'s dependencies on the two business crates and keep it isolated from GPUI. Record the platforms and results measured with real providers and cross-platform leases; optional third-party modules are tested through ports, and real assembly ships with their own modules. Start the UI work after this batch's acceptance passes.

## 9. UI support interfaces

This section completes every support interface of the [app module specification](../../architecture/modules/app.md) for `ui`: re-exports of public types, synchronous reads of pending interactions, 50 ms progress event coalescing, session/skill/automation/mention candidate queries, provider and model settings and balance queries, document sessions, project overview/rename/export of unopened projects/creating canvases and arrangement, conversion between the global asset library and canvas assets, canvas run orchestration/quoting and cost confirmation, the `test-support` test harness, project full-text search and replace, and personalization documents/local memory plus `agentNodeTools` permissions.

### Implementer rules

- Work in a separate worktree and modify only the paths listed in the **Files** column of the assigned task; modifying files of other tasks is strictly forbidden.
- All public signatures, type shapes, error codes and events follow the [app module specification](../../architecture/modules/app.md#contracts); do not invent public APIs in a task that are not written in the specification.
- No comments (`//` or `/* */`) may appear in code; outside tests, `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!` and `unsafe` are strictly forbidden.
- All user data and all disk writes to the project/data directories go through `workspace`; never bypass `workspace` and write user files directly with `std::fs` or `tokio::fs`.
- `crates/app` must not depend on `gpui`, `ui` or `library/*`, and must produce no UI localization copy; all errors and states use `AppError` stable codes and `StageCode`.
- Add no third-party dependency that is not approved by `MIGRATION_PLAN.md` §3; the `test-support` feature may only promote the existing `tempfile` to an optional dependency, and the default build must not compile `tempfile` or `test_support`.
- At the end of each task, run the commands listed under that task's **Completion criteria** and confirm that all pass.

### Dependency graph and parallel waves

- Dependencies: `U2`–`U9` and `U11` depend on `U1`. Start `U10` after `U5` is merged, reusing the actual document lock and codec. `U12` depends on `U2`–`U11`.
- Shared files (`Cargo.toml`, `Cargo.lock`, `crates/workspace/src/settings.rs`, `src/app.rs`, `src/contracts.rs`, `src/runtime.rs`, `src/startup.rs`, `src/project.rs`, `src/project_library.rs`, `src/watcher.rs`, `src/save.rs`, `src/platform_entry.rs`, `src/media_generation.rs`, `src/adapters/{connector_approvals,run_admission,model_stream,media_provider_plugin}.rs`) are all edited solely by `U1` in wave 1; in addition, before wave 1 ends, `U1` pre-creates method stub signatures for `src/tasks.rs`, wires the `Weak<Shared>` constructor argument into `src/adapters/tool_provider.rs`, and pre-creates compilable stubs and cross-module `pub(crate)` hooks for every new module in wave 2. Wave 2 starts only after wave 1 is merged, so `U1`'s preliminary changes to `tasks.rs` and `tool_provider.rs` have zero concurrency conflict with `U2`/`U11` in wave 2.
- Wave 2 tasks each have exclusive files. `U2`–`U9` and `U11` can run in parallel; `U10` uses a branch with `U5` already merged as its base and can run in parallel with the remaining tasks still in progress.
- Merge strategy: distribute wave 2 after wave 1 is merged; each subagent commits only the paths in its own list; `U12` in wave 3 handles merging, runs the cross-module integration tests, reviews per `code-review-skill` and runs the final acceptance commands to completion.

| Wave | Task | Prerequisite | Exclusive file ownership |
|---|---|---|---|
| 1 | U1 scaffolding, re-exports and public contract | §8 acceptance passed | All shared files, the existing lifecycle/watcher/coordination hooks, and compilable stubs for the 9 new modules |
| 2 | U2 synchronous pending reads and progress event coalescing | U1 | `crates/app/src/tasks.rs`, `crates/app/tests/ui_support_events.rs` |
| 2 | U3 session management, skills, automation and mention candidates | U1 | `crates/app/src/agent_queries.rs`, `crates/app/tests/agent_queries.rs` |
| 2 | U4 providers, model settings and balance queries | U1 | `crates/app/src/provider_settings.rs`, `crates/app/tests/provider_settings.rs` |
| 2 | U5 document sessions | U1 | `crates/app/src/documents.rs`, `crates/app/tests/documents.rs` |
| 2 | U6 project overview, rename, export and canvas arrangement | U1 | `crates/app/src/project_overview.rs`, `crates/app/tests/project_overview.rs` |
| 2 | U7 global asset library and canvas asset conversion | U1 | `crates/app/src/asset_library.rs`, `crates/app/tests/asset_library.rs` |
| 2 | U8 canvas run orchestration, quoting and cost confirmation | U1 | `crates/app/src/canvas_run.rs`, `crates/app/tests/canvas_run.rs` |
| 2 | U9 interface test support | U1 | `crates/app/src/test_support.rs`, `crates/app/tests/test_support_smoke.rs` |
| 2 | U10 project full-text search and replace | U5 merged | `crates/app/src/text_search.rs`, `crates/app/tests/text_search.rs` |
| 2 | U11 personalization documents, local memory and node tool permissions | U1 | `crates/app/src/personalization.rs`, `crates/app/src/adapters/{tool_provider,skill_catalog}.rs`, `crates/app/tests/personalization.rs` |
| 3 | U12 merge review and overall acceptance | U2–U11 | Cross-module integration verification, final review of the root `Cargo.lock`, and overall acceptance |

### Final file tree (added and modified by this section)

| File | Responsibility |
|---|---|
| `crates/app/Cargo.toml`, `Cargo.lock` | Declare the `test-support` feature and the optional `tempfile` dependency |
| `crates/workspace/src/settings.rs` | `SettingsStore::set_many_if` and settings batch atomicity tests, owned exclusively by U1 |
| `crates/app/src/app.rs` | Register the 8 new business modules and the conditionally compiled `test_support` module |
| `crates/app/src/contracts.rs` | Re-export business types, extend `SettingsPatch::{with_path, paths}`, the `as_u64` and `Display` of `CanvasId`/`DocumentId`, `SaveToAssets::{output_id, with_output_id}`, `AssetSort::Size`, expose all new structs/enums, `project_export_file_name`, `ApprovalRequest::GenerationCost` and the new `AppEvent` variants |
| `crates/app/src/runtime.rs`, `startup.rs` | Extend `Shared` (balance cache, quote cache, personalization write lock, test provider injection slots) and `Project` (document table, node run state table); `update_settings` submits `SettingsPatch::values()` and `paths()` atomically through `SettingsStore::set_many_if` |
| `crates/app/src/project.rs`, `project_library.rs`, `watcher.rs`, `save.rs`, `platform_entry.rs`, `media_generation.rs` | Wire in `ProjectsChanged`, document external changes and close/file operation coordination, canvas run cancellation and recovery of unfinished media tasks, target attachment and test double hooks |
| `crates/app/src/adapters/{connector_approvals,run_admission,model_stream,media_provider_plugin}.rs` | Complete the `GenerationCost` branch matching; promote `AgentManager`/`for_handle`/`ensure_current_project` to `pub(crate)` and add `runtime()`, `close_session_by_file` and injection of `Weak<Shared>` into `AppToolProvider`; `model_stream` reads `settings.customProviders` and the test text provider hooks; `media_provider_plugin` reads `settings.mediaProviderConfigs` |
| `crates/app/src/tasks.rs` | Synchronous reads of pending questions/approvals, the `GenerationCost` approval lifecycle, 50 ms progress event coalescing |
| `crates/app/src/agent_queries.rs` | Session list/delete, skill and automation queries, `mention_candidates` and `resolve_mention` |
| `crates/app/src/provider_settings.rs` | Reading and writing text and media provider settings, model discovery, legacy `.ts` deletion, `media_balance` and its cache |
| `crates/app/src/documents.rs` | Document sessions (open, encoding detection and write-back, saving and conflicts, external changes, close and rename/delete coordination) |
| `crates/app/src/project_overview.rs` | Project overview, project rename, export of unopened projects, `project_export_file_name`, creating canvases and canvas arrangement |
| `crates/app/src/asset_library.rs` | Global asset library CRUD/search/import, putting assets and external files onto a canvas, saving selected node output to the asset library |
| `crates/app/src/canvas_run.rs` | Canvas topological run orchestration, concurrency limits, streaming text node generation, quote cache and `GenerationCost` confirmation, reopen recovery |
| `crates/app/src/test_support.rs` | `#[cfg(feature = "test-support")]` test harness, recording fake platform ports and scripted providers |
| `crates/app/src/text_search.rs` | Project disk full-text search (four hard limits and skip rules) and serial batch replace (including coordination with open documents) |
| `crates/app/src/personalization.rs` | The sole read, write and delete entry points for `<data directory>/AGENTS.md` and `<data directory>/memories/memory.md` |
| `crates/app/src/adapters/skill_catalog.rs`, `crates/app/src/adapters/tool_provider.rs` | Wire in personalization documents and the `["settings", "personalization", "memoryEnabled"]` switch; wire in node tool permission filtering from `["settings", "agentNodeTools"]` (using the `Weak<Shared>` injected by U1) |
| `crates/app/tests/{ui_support_events,agent_queries,provider_settings,documents,project_overview,asset_library,canvas_run,test_support_smoke,text_search,personalization}.rs` | Headless integration tests for each corresponding Wave 2 task |

### Data flow sketch

```text
ui ─AppHandle─▶ contracts / runtime
                  ├── tasks.rs (pending_question/approval, 50ms coalescer, GenerationCost)
                  ├── agent_queries.rs ──▶ AgentManager / SkillCatalog / AssetLibrary
                  ├── provider_settings.rs ──▶ SettingsStore / TextClient / MediaClient
                  ├── documents.rs ──▶ Workspace (read_limited / write_checked) ◀── watcher.rs
                  ├── project_overview.rs ──▶ ProjectRegistry / Workspace / CanvasDocument
                  ├── asset_library.rs ──▶ data_dir/assets WorkspaceRoot ◀──▶ CanvasSlot
                  ├── canvas_run.rs ──▶ CanvasSlot + TextClient + MediaClient + tasks.rs
                  ├── text_search.rs ──▶ Workspace + documents.rs (serial lock and ExternalChange)
                  └── personalization.rs ──▶ data_dir Workspace ──▶ skill_catalog.rs
```

### U1 Scaffolding, re-exports and public contract

- **Purpose** Establish all shared types, re-exports, lifecycle hooks and compilable module stubs in one pass, so that wave 2 tasks enter their own exclusive files in dependency order and can pass `cargo build -p app` independently.
- **Prerequisites** §8 acceptance passed. Compare the re-exported symbols item by item against the [app module specification](../../architecture/modules/app.md#contracts) and `crates/{types,workspace,canvas,agent,providers}/src/contracts.rs`.
- **Files**
  - Modify: `crates/workspace/src/settings.rs` (implement `SettingsStore::set_many_if` and atomicity unit tests per the [workspace settings contract](../../architecture/modules/workspace.md#settings-file-and-project-list)).
  - Modify: `crates/app/Cargo.toml`, `Cargo.lock` (add `tempfile = { version = "3", optional = true }` to `[dependencies]`, add `[features] test-support = ["dep:tempfile"]`, keep `[dev-dependencies]` compatible).
  - Modify: `crates/app/src/app.rs` (declare the new modules `agent_queries`, `asset_library`, `canvas_run`, `documents`, `personalization`, `project_overview`, `provider_settings`, `text_search` and `#[cfg(feature = "test-support")] pub mod test_support;`).
  - Modify: `crates/app/src/contracts.rs` (add all new `pub use` re-exports, extend `SettingsPatch` with `pub fn with_path(mut self, path: Vec<String>, value: Value) -> Self` and `pub fn paths(&self) -> &[(Vec<String>, Value)]`, add `pub fn as_u64(self) -> u64` and `impl std::fmt::Display` to `CanvasId` and `DocumentId`, add `pub output_id: Option<String>` and `pub fn with_output_id(mut self, output_id: String) -> Self` to `SaveToAssets`, add `Name`/`ModifiedNewest`/`Size` to `AssetSort`, accept `expected: SettingsRevision` by value in `apply_text_provider_settings` and `apply_media_provider_settings`, add `pub fn project_export_file_name(name: &str) -> String`, `ApprovalRequest::GenerationCost`, the new `AppEvent` variants `ProjectsChanged`/`DocumentSaved`/`DocumentSaveFailed`/`DocumentReloaded`/`NodeRunChanged`, `AppSnapshot::documents()`, `GenerationRequest::{with_target, target}`, and all new public structs and enums).
  - Modify: `crates/app/src/runtime.rs`, `crates/app/src/startup.rs` (add a balance cache container, a quote cache container, a personalization document write lock, and `#[cfg(feature = "test-support")]` scripted text/media provider injection slots to `Shared`; add an open-document index and a canvas run state index to `Project`; have `AppHandle::subscribe()` populate `AppSnapshot::documents()`; have `AppHandle::update_settings` in `startup.rs` reject empty nested paths and empty path segments, then pass root keys in `patch.values()` iteration order and nested paths in `patch.paths()` insertion order to `store.set_many_if` in one call, keeping the existing error mapping and publishing `SettingsChanged` on success).
  - Modify: `crates/app/src/project.rs`, `crates/app/src/project_library.rs`, `crates/app/src/watcher.rs`, `crates/app/src/save.rs`, `crates/app/src/platform_entry.rs`, `crates/app/src/media_generation.rs` (wire in `ProjectsChanged`, document close/external change/file operation coordination, canvas run cancellation and recovery of unfinished `data.mediaTask`, `GenerationRequest::target()` binding, and the `#[cfg(feature = "test-support")]` media test double hooks).
  - Modify: `crates/app/src/adapters/connector_approvals.rs` (complete the `ApprovalRequest::GenerationCost { .. }` branch in both `ApprovalRequest` `match`es).
  - Modify: `crates/app/src/adapters/run_admission.rs` (promote `AgentManager`, `AgentManager::for_handle` and `AgentManager::ensure_current_project` to `pub(crate)`; add `pub(crate) fn runtime(&self) -> &AgentRuntime` and `pub(crate) async fn close_session_by_file(&self, project_id: u64, file: &SessionFile) -> Result<(), AppError>`, which looks up and removes the active `SessionHandle` by `SessionFile` inside the `projects` lock, releases the lock, then calls `self.runtime.close_session(&handle)` ignoring `AgentError::SessionNotFound`, and returns `Ok(())` directly when not open; pass `Weak::clone(&weak)` where `AppToolProvider` is constructed).
  - Modify: `crates/app/src/adapters/tool_provider.rs` (add a read-only settings snapshot closure `settings: Arc<dyn Fn() -> Option<Map<String, Value>> + Send + Sync>` to `AppToolProvider`, with the constructor signature updated to `pub(crate) fn new(settings, providers) -> Self`; `run_admission.rs` captures `Weak<Shared>` at construction and reads the current settings snapshot each time tools are taken. `tools()` skips node tool permission filtering when the closure cannot reach the application; the `agentNodeTools` filtering logic is left for U11 in wave 2).
  - Modify: `crates/app/src/adapters/model_stream.rs` (update `provider_values_from_settings`: prefer `snapshot["settings"]["customProviders"]` with a top-level `snapshot["customProviders"]` fallback, then keep the existing `providers` / `ai.providers` / `stores["openflow.providers"]`; and under `#[cfg(feature = "test-support")]` prefer the `ScriptedTextProvider` injected into `Shared`).
  - Modify: `crates/app/src/adapters/media_provider_plugin.rs` (update `extract_provider_configs`: append top-level `mediaProviderConfigs` and `settings.mediaProviderConfigs` after the existing sources, so that the latter has the highest priority when `collect_provider_configs` merges).
  - Modify: `crates/app/src/tasks.rs` (only add `pub(crate)` stub method signatures `emit_node_run_progress` and `register_generation_cost_approval` plus empty `pending_question`/`pending_approval` stubs, ensuring that U2 and U8 in wave 2 do not block each other).
  - Create (compilable stubs): `crates/app/src/agent_queries.rs`, `crates/app/src/provider_settings.rs`, `crates/app/src/documents.rs` (provide `pub(crate)` stubs for `refresh_external_change`, `coordinate_entry_change` and `close_all_for_project` for U1's lifecycle wiring, preserving existing operation behavior with an empty document table), `crates/app/src/project_overview.rs`, `crates/app/src/asset_library.rs`, `crates/app/src/canvas_run.rs`, `crates/app/src/text_search.rs`, `crates/app/src/personalization.rs`, `crates/app/src/test_support.rs`.
- **Interfaces** Declare in full, strictly per the [app module specification](../../architecture/modules/app.md#provided), all public re-exports, `SettingsPatch::{with_path, paths}`, `CanvasId::{as_u64, Display}`, `DocumentId::{as_u64, Display}`, `SaveToAssets::{output_id, with_output_id}`, `AssetSort::Size`, the free function `project_export_file_name`, the new `AppHandle` method signatures (where `apply_text_provider_settings` and `apply_media_provider_settings` accept `expected: SettingsRevision` by value), all public structs/enums, the new `AppEvent` variants, `ApprovalRequest::GenerationCost` and `#[cfg(feature = "test-support")] pub mod test_support`. Mark every struct with public fields and every public enum that crosses a crate boundary as `#[non_exhaustive]`, and provide `new(...)` and chained builders for structs with public fields.
- **Steps**
  1. Update `crates/app/Cargo.toml` to add the optional `tempfile` dependency and the `test-support` feature, and run `cargo metadata --no-deps` and `cargo check -p app --features test-support` to sync `Cargo.lock` (without changing other crate versions).
  2. Add all new re-exports, `SettingsPatch::{with_path, paths}`, `as_u64` / `Display` for `CanvasId` and `DocumentId`, `SaveToAssets::{output_id, with_output_id}`, `AssetSort::Size`, all type definitions/builders/accessors, `ApprovalRequest::GenerationCost` and the new `AppEvent` variants to `crates/app/src/contracts.rs`, and extend the `contracts_compile` unit test in `contracts.rs` with `Send + Sync` checks, builders, formatting and size checks for the new types.
  3. Complete `ApprovalRequest::GenerationCost { .. }` in both branches of `crates/app/src/adapters/connector_approvals.rs` that match `ApprovalRequest`.
  4. Implement `SettingsStore::set_many_if` in `crates/workspace/src/settings.rs`, reusing the existing settings write lock, disk revision validation, path application, permission and cache updates. Fully apply all changes to the candidate object first, then perform at most one atomic write. An empty batch goes through the same revision validation and writes nothing. Extend the `Shared` and `Project` fields in `crates/app/src/runtime.rs` and `startup.rs`, populate `documents` in `AppHandle::subscribe()`, and connect `AppHandle::update_settings` to the batch settings interface.
  5. Wire the preceding `pub(crate)` hooks and empty stubs into `crates/app/src/project.rs`, `project_library.rs`, `watcher.rs`, `save.rs`, `platform_entry.rs`, `media_generation.rs`, `adapters/run_admission.rs` (promote `AgentManager`/`for_handle`/`ensure_current_project`, add `runtime()` and `close_session_by_file`, pass `Weak::clone(&weak)` to `AppToolProvider::new`), `adapters/tool_provider.rs` (wire in `handle: Weak<Shared>`), `adapters/model_stream.rs` (`provider_values_from_settings` supports `settings.customProviders` plus a top-level fallback), `adapters/media_provider_plugin.rs` (`extract_provider_configs` supports `settings.mediaProviderConfigs` plus a top-level fallback) and `tasks.rs`.
  6. Declare all new modules in `crates/app/src/app.rs` and create the 9 new module stub files (their public methods return `Err(unavailable())` or an empty `Vec`; document lifecycle hooks do not change the existing saving, watching and project closing behavior with an empty table).
- **Caveats and pitfalls**
  - Do not re-export `agent::ApprovalRequest` or `agent::ApprovalDecision`, to avoid clashing with the same-named types in `app`.
  - Every struct marked `#[non_exhaustive]` with public fields (such as `CostReminder`, `SaveToAssets`, `MentionQuery`, `TextSearchRequest`, `TextReplaceExpectedMatch`, `TextReplaceFile`, `TextReplaceRequest`) must provide `pub fn new(...)` (or `Default`), otherwise the external crate `ui` cannot construct it.
  - The `test_support` module and the test injection slots in `Shared` must be strictly isolated with `#[cfg(feature = "test-support")]`, ensuring the default build has zero warnings and zero test dependencies.
  - `crates/app/src/tasks.rs` and `crates/app/src/adapters/tool_provider.rs` are distributed to wave 2 only after wave 1 (U1) is merged; U1 only adds method signature stubs in `tasks.rs` and only wires the `handle: Weak<Shared>` constructor argument in `tool_provider.rs`, and when wave 2 is merged, U2's `tasks.rs` and U11's `tool_provider.rs` take precedence, so there is no parallel conflict.
  - `extract_provider_configs` calls `target.insert` in array order, overwriting old entries, so `settings.mediaProviderConfigs` must come last in `sources` (immediately after the top-level `mediaProviderConfigs`), ensuring that it overrides old keys instead of being overwritten back by old `providers` keys.
  - `close_session_by_file` must release the `self.projects` lock before `.await`ing `self.runtime.close_session(&handle)`, and must never hold `StateMutex` across an `.await` point.
- **Logging** No new business logging (this task only builds the contract and stubs; each business log is emitted by the corresponding wave 2 task).
- **i18n** No new business copy; confirm that `contracts.rs` contains no UI display string and that all errors keep `ErrorCode` stable codes.
- **Tests** Extend the `contracts_compile` unit test in `crates/app/src/contracts.rs` to cover the `Send + Sync` bounds, builders and default construction of all new public types (for example `CostReminder::default()` is `enabled: true, amount: 30.0`, `PersonalizationRevision::missing().file().is_none()`, `SettingsPatch::with_path`, `SaveToAssets::with_output_id`, `AssetSort::Size`, the `as_u64` and `Display` of `CanvasId`/`DocumentId`); and in the unit tests of the corresponding modules verify that `update_settings` mixing root keys and `SettingsPatch::with_path` writing `["settings", "ui", "theme"]` applies in order and preserves sibling keys and unknown root keys (an empty path or an empty path segment returns `workspace.invalid_settings_value` and writes nothing), that `provider_values_from_settings` reads `settings.customProviders`, and that `extract_provider_configs` reads `settings.mediaProviderConfigs`.
  - In `crates/workspace/src/settings.rs`, verify: root keys and nested keys of the same batch apply in order and preserve unrelated fields; when a later path is invalid, earlier changes are also not written, and the disk and cache stay unchanged; nothing is written when the cache or disk revision conflicts; an empty batch still checks a disk revision that was externally modified, a successful empty batch keeps the revision, and no file is created when it does not exist.
- **Completion criteria** `cargo build -p app --locked`, `cargo build -p app --features test-support --locked`, `cargo clippy -p app --all-targets --all-features --locked -- --deny warnings`, `cargo test -p app --lib --locked` and `cargo test -p workspace --lib --locked settings::tests` all pass (exit code 0, 0 warnings), and all existing integration tests do not regress.

### U2 Synchronous pending reads and progress event coalescing

- **Purpose** Give `ui` O(1) reads of pending questions and approvals, support the independent expiry semantics of `GenerationCost` approvals, and coalesce high-frequency progress events in per-task 50 ms windows (combined with `run_canvas`'s limit of at most 4 concurrently active nodes, keeping the progress event rate at or below `4 × 20 = 80` per second), so that large canvas runs do not make the 256-capacity event channel return `ResyncRequired` frequently.
- **Prerequisites** U1 complete. Read the existing task/question/approval table implementation in `crates/app/src/tasks.rs` and the pending connector approval interface in `crates/app/src/adapters/connector_approvals.rs`.
- **Files**
  - Modify: `crates/app/src/tasks.rs` (implement `pending_question`, `pending_approval`, the registration and reply semantics of `GenerationCost` approvals, and the 50 ms progress event coalescing scheduler).
  - Create: `crates/app/tests/ui_support_events.rs` (integration tests).
- **Interfaces**
  - `AppHandle::pending_question(&self, id: &QuestionId) -> Option<PendingQuestion>`
  - `AppHandle::pending_approval(&self, id: &ApprovalId) -> Option<PendingApproval>`
  - `pub(crate) fn AppHandle::emit_node_run_progress(&self, canvas: CanvasId, node: NodeId, state: NodeRunState, progress_only: bool)`
  - `pub(crate) fn AppHandle::register_generation_cost_approval(&self, project_id: u64, summary: ProjectSummary, task_id: TaskId, execution_id: u64, request: ApprovalRequest) -> (ApprovalId, oneshot::Receiver<Result<ApprovalDecision, AppError>>)`
- **Steps**
  1. In `crates/app/src/tasks.rs`, implement `pending_question` (reads `state.tasks.pending_questions`) and `pending_approval` (checks `state.tasks.pending_approvals` first, then falls back to `self.connector_pending_approvals()`), both O(1) with no I/O and no `await`.
  2. In `TaskRegistry`, distinguish Agent approvals (`AgentCommand`/`AgentPatch`, whose expired/duplicate replies return `agent.approval_invalid`) from cost approvals (`GenerationCost`, whose expired/duplicate replies return `app.request_expired` and which accept `Approve`/`Deny`/`Abort`). Implement `register_generation_cost_approval`, removing entries atomically and waking the waiter when the project switches or the task ends or is cancelled.
  3. In `update_task_progress`, distinguish "only `TaskProgress` changed" from "`TaskState` changed": when the task is `TaskState::Running` and less than 50 ms have passed since that `TaskId` last published `TaskChanged`, update only the latest `TaskProgress` in the task table and register for that `TaskId` a delayed flush task that fires at the end of the 50 ms window (reusing `Shared::runtime`); `TaskState` changes, terminal states, cancellation requests, questions and approvals are always published immediately and cancel that task's pending flush marker.
  4. Implement `emit_node_run_progress` with the same 50 ms coalescing rule: coalesce `NodeRunChanged` updates for the same `(CanvasId, NodeId)` that change only progress, and publish state variant changes or terminal states immediately; clear pending flush state when the canvas or project closes.
- **Caveats and pitfalls**
  - The 50 ms timer must be created inside `self.0.runtime.spawn(...)`; calling `tokio::time` on the caller's thread is strictly forbidden, ensuring that synchronous methods called from non-Tokio threads (the GPUI thread) never panic.
  - When flushing at the end of the window, re-check that the task/node has not reached a terminal state and has not already been flushed by an immediate event, so that stale progress does not flow backwards and overwrite a terminal event.
  - `pending_approval` must not call `connector_pending_approvals()` while holding the `self.state()` lock (follow the rule of taking the external lock first or taking short locks separately, to avoid deadlock).
- **Logging** Log with `logging::info!` in `register_generation_cost_approval` and in `answer_approval` when handling cost approvals (fields: `approval_id`, `task_id`, `decision` or `outcome`; prompts and provider keys are forbidden); high-frequency progress coalescing logs at `trace` level or not at all, and never logs per event at `debug` or above.
- **i18n** Produces no UI copy. Codes localized by `ui`: `app.request_expired` (`en`: `"Request expired or already resolved."`, `zh-CN`: `"请求已失效或已处理。"`), `agent.approval_invalid` (reusing the existing agent code).
- **Tests** In `crates/app/tests/ui_support_events.rs`:
  - Verify that the IDs in `QuestionChanged`/`ApprovalChanged` notifications can be read immediately through `pending_question`/`pending_approval` (covering all three approval kinds: Agent, connector and cost confirmation), and that they return `None` immediately after a reply or a project switch.
  - Verify that `GenerationCost`'s `Approve`/`Deny`/`Abort`, duplicate replies and project switches return `app.request_expired`, while an expired `AgentCommand` still returns `agent.approval_invalid`.
  - With a controllable clock, simulate 4 concurrently active tasks (and a 1000-node run executed in batches of 4) each emitting dozens of progress updates per second; with per-task 50 ms coalescing (rate ≤ 80 per second), a single subscriber on a 256-capacity channel does not receive `ResyncRequired`, and always eventually receives the latest progress together with all terminal, question and approval events (terminal states, questions and approvals are never coalesced or swallowed).
  - Verify that `NodeRunChanged` updates changing only progress are coalesced over 50 ms, while state transitions (`Running` → `Succeeded`/`Failed`) are published immediately.
- **Completion criteria** `cargo test -p app --locked --test integration ui_support_events::` and `cargo test -p app --locked --test integration task_integration::` all pass.

### U3 Session management, skills, automation and mention candidates

- **Purpose** Provide listing and safe deletion of the current project's Agent sessions, skill lists, automation configuration forwarding, and paged search across the three sources of the input box's `@` menu plus mention resolution.
- **Prerequisites** U1 complete. Read `master:apps/web/src/components/agent/index.vue` (`removeConversation`), `master:apps/web/src/components/agent/menu.vue` (`renameHistory`), `master:apps/server/src/agent/mentionSources.ts` (`queryMentionNodes`, `mentionNodeOutputs`, `createCanvasMention`, `mentionAssetType`), `master:apps/server/src/agent/mentionFiles.ts` (`listMentionCanvases`, `queryStoredMentionNodes`, `storedMentionOutput`, `selectMentionAsset`) and `master:apps/web/src/components/agent/mentionMenu.vue`; check `AgentMention`, `MentionSource`, `SessionSummary`, `SkillEntry`, `Automation` and `AutomationCommand` in `crates/agent/src/contracts.rs`.
- **Files**
  - Modify (fill the stub): `crates/app/src/agent_queries.rs`.
  - Create: `crates/app/tests/agent_queries.rs`.
- **Interfaces**
  - `AppHandle::list_agent_sessions(&self) -> Result<Vec<SessionSummary>, AppError>`
  - `AppHandle::delete_agent_session(&self, file: &SessionFile) -> Result<(), AppError>`
  - `AppHandle::list_skills(&self) -> Result<Vec<SkillEntry>, AppError>`
  - `AppHandle::automations(&self) -> Result<Vec<Automation>, AppError>`
  - `AppHandle::update_automation(&self, command: AutomationCommand) -> Result<Vec<Automation>, AppError>`
  - `AppHandle::mention_candidates(&self, query: MentionQuery) -> Result<MentionPage, AppError>`
  - `AppHandle::resolve_mention(&self, candidate: MentionCandidateRef) -> Result<AgentMention, AppError>`
- **Steps**
  1. In `crates/app/src/agent_queries.rs`, forward `list_agent_sessions`, `automations` and `update_automation` to the current project workspace of `AgentRuntime` through `AgentManager::for_handle(self)?`, `manager.ensure_current_project()?` and `manager.runtime()` (returning `app.no_project` when no project is open).
  2. Implement `list_skills`: call `AppSkillCatalog::load` (carrying the current project's `WorkspaceId`) and return `resources.skills`.
  3. Implement `delete_agent_session`: within project-level file operation coordination, first obtain `(project_id, _, workspace_id, workspace)` through `manager.ensure_current_project()?`, call `manager.runtime().list_sessions(&workspace_id)` to verify that the target belongs to the current project (returning `app.not_found` when missing), is not running (otherwise `app.session_running`), and that the project has more than 1 session (otherwise `app.last_session`); call `manager.close_session_by_file(project_id, file).await?` to release the corresponding active session state in memory, then delete `.agent/sessions/<file>` through `Workspace::prepare_deletion` + `remove`; read-only sessions written by `master` may also be deleted.
  4. Implement `mention_candidates`:
     - `CurrentCanvas { canvas }`: read the snapshot of the open `CanvasSlot` and match the query text case-insensitively against the node's `data.label` (defaulting to the node ID, truncated to 255 characters) and the node ID; expand multi-output nodes into one item per output (output names truncated to 160 characters), extracting output types and thumbnails per the `mentionSources.ts` rules; clamp the page limit to `1..=50` (default 20) and scan at most 2000 nodes per page; bind the cursor to `(canvas_edit_revision, normalized_query, offset)`, and return `app.stale_cursor` on mismatch.
     - `ProjectCanvases`: walk the current project (skipping `assets` and `.agent`, ASCII case-insensitive), identify canvases with `canvas::is_canvas_header`, sort by name, and support query filtering and pagination.
     - `CanvasFile { path }`: reuse the `CanvasSlot` if the canvas is open; otherwise parse it read-only and maintain an offline canvas cache of at most 2 entries / 256 MiB in total (re-checking `FileRevision` each time), returning node candidates with the same pagination and cursor rules as `CurrentCanvas`.
     - `Assets { directory }`: delegate to `AppHandle::list_assets` and map `AssetEntry` to `MentionCandidateRef::{AssetDirectory, AssetFile}`, mapping `workspace.stale_cursor` uniformly to `app.stale_cursor`.
  5. Implement `resolve_mention`:
     - Passing `CanvasFile` or `AssetDirectory` returns `agent.mention_invalid`.
     - `CanvasOutput { canvas, node, output_id }`: read the node from the open canvas when possible, otherwise from the on-disk canvas; a missing node returns `app.not_found`; when `output_id` is `None`, return `dataType: "NODE", value: null`; a specified output without usable content returns `app.node_input_missing`; a `STRING` output coming from `textPath` is read through `Workspace::read_limited` up to 400 000 bytes and verified to decode to at most 100 000 characters (returning `app.file_too_large` when exceeded); produce `MentionSource::Canvas` and a `label` truncated to 500 characters.
     - `AssetFile { path }`: read metadata from the global asset library root, returning `app.not_found` when missing, `agent.mention_invalid` for an empty file, and `app.file_too_large` above 100 MiB; classify per `mentionAssetType`, reading the body of text types under the 400 000 byte / 100 000 character limit and returning `{ url, mimeType }` for other types, producing `MentionSource::Asset`.
- **Caveats and pitfalls**
  - Cursor parse failures (malformed cursors, cross-scope cursors, changed canvas revision, changed query text) always return `app.stale_cursor`; never panic or fall back to page 0.
  - Text truncation (255 / 160 / 500 characters) must follow Unicode character boundaries (`chars().take(n)`); byte slicing is strictly forbidden.
  - When `delete_agent_session` deletes an unopened session or a read-only `master` history session, `manager.close_session_by_file` returns `Ok(())` safely because there is no active handle or it ignores `AgentError::SessionNotFound`, and then the file on disk is deleted as usual.
  - During the parallel wave 2 phase the `Assets` scope depends on U7's `list_assets` implementation; this task's tests focus on the canvas/session/skill/automation paths, and the asset mention end-to-end path is covered by the same test suite after U12 merges.
- **Logging** On a successful `delete_agent_session`, `logging::info!(session_file = %file, "agent session deleted")`; when the offline canvas cache is invalidated or parsing fails in `mention_candidates`, log `logging::warn!` (only `error.code`, never the query text or node body).
- **i18n** Produces no UI copy. Codes localized by `ui`: `app.session_running` (`en`: `"Cannot delete a running session."`, `zh-CN`: `"无法删除正在运行的会话。"`), `app.last_session` (`en`: `"Cannot delete the only session in the project."`, `zh-CN`: `"无法删除项目中唯一的会话。"`), `app.stale_cursor` (`en`: `"Results changed. Please search again."`, `zh-CN`: `"列表已变化，请重新搜索。"`), `app.node_input_missing`, `app.file_too_large`, `agent.mention_invalid`.
- **Tests** In `crates/app/tests/agent_queries.rs` cover:
  - `list_agent_sessions` lists native and read-only `master` sessions; `delete_agent_session` successfully deletes ordinary and read-only sessions, rejects a running session (`app.session_running`), rejects the only session (`app.last_session`), and rejects a missing session (`app.not_found`).
  - `list_skills` merges project and global skills; `automations` and `update_automation` round-trip.
  - `mention_candidates`: `CurrentCanvas` multi-output expansion, label truncation, paging cursors, `app.stale_cursor` after an edit, the 2000-node scan limit, `ProjectCanvases` skipping `assets` and `.agent`, and `CanvasFile` reading an unopened canvas.
  - `resolve_mention`: canvas text (embedded and `textPath`), media output, a node without output returning `app.node_input_missing`, more than 100 000 characters returning `app.file_too_large`, a missing node returning `app.not_found`, and passing `CanvasFile`/`AssetDirectory` returning `agent.mention_invalid`.
- **Completion criteria** `cargo test -p app --locked --test integration agent_queries::` all pass.

### U4 Providers, model settings and balance queries

- **Purpose** Provide revision-safe reads and writes of text/media provider settings (preserving unknown fields and never leaking keys), model list discovery from draft configuration, safe deletion of legacy `.ts` media providers, and media balance queries cached by connection revision.
- **Prerequisites** U1 complete. Read `master:apps/web/src/stores/settings.ts` (`customProviders`, `getMediaCostReminder`, `mediaProviderConfigs`), `master:apps/web/src/components/settings/panels/languageModel/addCustomProviderDialog.vue` (`fetchModels`), `master:apps/web/src/components/settings/panels/mediaModel/index.vue`, `crates/app/src/adapters/legacy_providers.rs`, `crates/app/src/adapters/media_provider_plugin.rs` and `crates/providers/src/contracts.rs` (`TextClient::list_models`, `MediaClient::balance`, `ProviderBalance`, `KeyBalance`, `provider_config_from_value`).
- **Files**
  - Modify (fill the stub): `crates/app/src/provider_settings.rs`.
  - Create: `crates/app/tests/provider_settings.rs`.
- **Interfaces**
  - `AppHandle::text_provider_settings(&self) -> Result<TextProviderSettings, AppError>`
  - `AppHandle::apply_text_provider_settings(&self, expected: SettingsRevision, change: TextProviderChange) -> Result<TextProviderSettings, AppError>`
  - `AppHandle::discover_text_models(&self, draft: TextProviderDraft) -> Result<TaskHandle<Vec<DiscoveredModel>>, AppError>`
  - `AppHandle::media_provider_settings(&self) -> Result<MediaProviderSettings, AppError>`
  - `AppHandle::apply_media_provider_settings(&self, expected: SettingsRevision, change: MediaProviderChange) -> Result<MediaProviderSettings, AppError>`
  - `AppHandle::media_balance(&self, provider: &str, fresh: bool) -> Result<TaskHandle<ProviderBalanceSnapshot>, AppError>`
- **Steps**
  1. Implement `text_provider_settings`: read `["settings", "customProviders"]` (with a top-level `customProviders` fallback) and the current `SettingsRevision` from `SettingsStore`, parse entries with `providers::provider_config_from_value`, and expose only `ProviderConfig` and `has_api_key: bool` (the key itself is stripped and not returned).
  2. Implement `apply_text_provider_settings`: in addition to calling `ProviderConfig::validate()` (HTTP(S), no credentials or fragment, valid request headers, non-empty ID/label, etc.), add the following checks directly in `crates/app/src/provider_settings.rs`, returning `providers.invalid_config` if any fails:
     - The URL must contain no query string: `config.api_url.query().is_none()`;
     - The Provider ID must match `^[A-Za-z0-9][A-Za-z0-9._-]*$` (the first character is an ASCII letter or digit, the rest are ASCII letters, digits or `.`/`_`/`-`);
     - Provider IDs must be unique across providers in ASCII case-insensitive comparison (`Upsert` may replace itself when modifying the same ID, but must not collide with another stored provider's `id` after case folding);
     - `model.id` must be unique within the same provider's `config.models` (neither `Upsert` nor `UpdateModel` may produce a duplicate `model.id`).
     `Upsert` with `api_key: None` keeps the stored key for the same ID, and `Some("")` clears it; preserve every `"settings"` sibling key outside `["settings", "customProviders"]`, unknown root keys and unknown fields inside entries (`extra`), submit through `SettingsStore::set_if(&expected, &["settings", "customProviders"], ...)`, return `app.conflict` on a revision mismatch and publish `SettingsChanged` on success.
  3. Implement `discover_text_models`: resolve the draft key (defaulting to the stored key for the same ID read from `["settings", "customProviders"]` or the top-level fallback), run the `ProviderConfig::validate()` above plus the URL query string and Provider ID format checks, register a task and inside the async task call `TextClient::new(config, Secret::new(key))?.list_models(cancel)` (returning the injected `ScriptedTextProvider`'s preset list directly under `#[cfg(feature = "test-support")]` when present); the result is never written to settings, and cancelling the handle aborts the request and returns `app.cancelled`.
  4. Implement `media_provider_settings`: assemble the media registry to obtain each provider's `ProviderDescriptor`, merge configuration from `["settings", "mediaProviderConfigs", <id>]` (with a top-level `mediaProviderConfigs.<id>` fallback) (filtering key fields and setting only `has_api_key`), compute `available_models` from the required fields, read the cost reminder from `["settings", "mediaCostReminders", <id>]` (with a top-level `mediaCostReminders.<id>` fallback, defaulting to `CostReminder::new(true, 30.0)`), and call `adapters::legacy_providers::scan_providers` to list legacy `.ts` providers.
  5. Implement `apply_media_provider_settings`: `Configure`/`Clear` write `["settings", "mediaProviderConfigs", <provider>]` (`Clear` removes the provider key and writes `["settings", "mediaProviderConfigs"]` back), and `SetCostReminder` writes `["settings", "mediaCostReminders", <provider>]`; all go through `SettingsStore::set_if(&expected, ...)`, preserving all `"settings"` sibling keys, unknown root keys and unknown fields, and publish `SettingsChanged` (`Configure` with `api_key: None` keeps the stored key, `Some("")` clears it); `RemoveLegacy { file_name, confirmation }` first verifies `confirmation == file_name` (otherwise `app.legacy_provider_confirmation_required`), then calls `adapters::legacy_providers::delete_provider`.
  6. Implement `media_balance`: verify `provider` is non-empty (blank returns `providers.invalid_config`) and compute the provider's current effective `connection_revision`; when `fresh == false` and the `Shared` balance cache hits `(provider, connection_revision)`, complete immediately with `from_cache() == true`; otherwise register a task and call `MediaClient::balance(provider, cancel)` with a 20-second timeout (supporting cancellation and the `#[cfg(feature = "test-support")]` double), update the cache and return `from_cache() == false` on success.
- **Caveats and pitfalls**
  - Never leak any `apiKey`/`token`/`secret` value in return values (`MediaProviderEntry::settings()`, `TextProviderEntry`), logs or error parameters.
  - Changing a media provider's configuration or key changes `connection_revision`; keying the cache by `(provider, connection_revision)` automatically invalidates the old account's balance.
  - When `SettingsStore` is unavailable (corrupt degraded mode), writes must return `app.settings_unavailable` and must never silently drop the change.
- **Logging** Configuration changes log `logging::info!(provider = %id, "provider settings updated")`; `discover_text_models` and `media_balance` log task start/end and duration (including `task_id`, `provider`, `from_cache`), and failures log `logging::warn!` with only `error.code`; logging keys, request header values and response bodies is strictly forbidden.
- **i18n** Produces no UI copy. `StageCode`: `"app.model_discovery"`, `"app.media_balance"`. Codes localized by `ui`: `app.conflict`, `app.settings_unavailable`, `app.legacy_provider_confirmation_required`, `app.legacy_provider_invalid`, `app.cancelled` and `providers.*` (including `providers.invalid_config`, `providers.unauthorized`, `providers.unsupported`).
- **Tests** In `crates/app/tests/provider_settings.rs`, use `crates/workspace/tests/fixtures/legacy-settings.json` and a local fake HTTP server to cover:
  - Adding/modifying/deleting a text provider and changing a single model: writes land in `settings.customProviders` and fully preserve `settings.ui`, `settings.stores`, `pluginInstalledAt`, `unknownRoot` from `legacy-settings.json` and unknown fields inside entries; `api_key: None` keeps the original key, `Some("")` clears it; return values carry no key; a stale revision returns `app.conflict`; a URL with a query string (`?k=v`), an invalid Provider ID (first character not alphanumeric or containing a space/slash), a cross-provider case-duplicate ID (`OpenAI` vs `openai`) and a duplicate `model.id` all return `providers.invalid_config`; and `model_stream` / `model_resolver` can immediately read the newly saved provider.
  - `discover_text_models`: successful model discovery, 401 returning `providers.unauthorized`, task cancellation returning `app.cancelled` with the settings file unchanged.
  - Media provider configure/clear/cost reminder default (`enabled: true, amount: 30.0`) and modification: writes land in `settings.mediaProviderConfigs` and `settings.mediaCostReminders` and `media_provider_plugin` can read them immediately; legacy `.ts` scanning, rejection of a wrong confirmation code (`app.legacy_provider_confirmation_required`) and deletion with the correct file name.
  - `media_balance`: the first query writes the cache, `fresh: false` hits the cache (`from_cache() == true`), `fresh: true` forces a refresh, the cache is automatically invalidated by connection revision after changing the key, an unsupported provider returns `providers.unsupported`, timeout and cancellation.
- **Completion criteria** `cargo test -p app --locked --test integration provider_settings::` all pass.

### U5 Document sessions

- **Purpose** Implement session management for project text files other than canvases, providing strict encoding detection and write-back, concurrency-safe saving and conflict handling based on directory entry keys and content revisions, and coordination with the file watcher and file operations.
- **Prerequisites** U1 complete. Read `master:apps/server/src/routes/workspaces/files/read.ts` (`snapshot`, `maxBytes`), `master:apps/web/src/lib/workspaceFiles.ts` (`readTextSnapshot`, `writeTextSnapshot`) and `master:apps/web/src/pages/workspace/panels/document/documentSession.ts` (`createDocumentSession`); check the [app specification document sessions](../../architecture/modules/app.md#document-sessions) and the conflict handling model in `crates/app/src/save.rs`.
- **Files**
  - Modify (fill the stub): `crates/app/src/documents.rs`.
  - Create: `crates/app/tests/documents.rs`.
- **Interfaces**
  - `AppHandle::open_document(&self, path: &WorkspacePath) -> Result<DocumentView, AppError>`
  - `AppHandle::document_view(&self, document: &DocumentId) -> Result<DocumentView, AppError>`
  - `AppHandle::save_document(&self, document: &DocumentId, text: String, resolution: Option<SaveResolution>) -> Result<DocumentView, AppError>`
  - `AppHandle::close_document(&self, document: &DocumentId) -> Result<(), AppError>`
  - `pub(crate)` internal coordination functions: `decode_text_bytes`, `encode_text_bytes`, `refresh_external_change`, `coordinate_entry_change`, `close_all_for_project`, `lock_document_for_replace`, `notify_open_document_replaced`.
- **Steps**
  1. Implement pure-Rust four-encoding `decode_text_bytes` and `encode_text_bytes` directly in `crates/app/src/documents.rs` (about 30 lines, no need to wait for the `text` crate): detect `TextEncoding::Utf16Le` (`FF FE`), `TextEncoding::Utf16Be` (`FE FF`) and `TextEncoding::Utf8Bom` (`EF BB BF`) from the leading BOM in that order, treating no BOM as `TextEncoding::Utf8`. `Utf8` / `Utf8Bom` strips the optional BOM, then rejects input containing a `\0` byte and strictly decodes with `std::str::from_utf8`; `Utf16Le` / `Utf16Be` strips the 2-byte BOM, verifies the remaining byte count is even, reads `u16` code units little-endian/big-endian, strictly decodes with `char::decode_utf16`, and rejects lone surrogates and any decoded `\0` character (which also blocks the UTF-32 LE BOM `FF FE 00 00`); any illegal or unsupported encoding returns `app.unsupported_text_encoding`. `encode_text_bytes` strictly preserves the original encoding and BOM on write-back: `Utf8` outputs the UTF-8 bytes directly, `Utf8Bom` writes `EF BB BF` + UTF-8, `Utf16Le` writes `FF FE` + little-endian `str::encode_utf16` bytes, and `Utf16Be` writes `FE FF` + big-endian `str::encode_utf16` bytes.
  2. Implement `open_document`: read the file through `Workspace::read_limited(path, 20 * 1024 * 1024, &cancel)` (returning `workspace.file_too_large` when exceeded), reuse the open `DocumentId` of an equivalent path in the same project by `WorkspaceEntryKey`, and register a `DocumentSlot` for a new session (holding a per-document serial `tokio::sync::Mutex`, the path, the directory entry key, the disk `FileRevision`, the `TextEncoding`, the latest on-disk text as `Arc<str>`, the latest save error and the external change state).
  3. Implement `document_view` (an O(1) read, returning `app.not_found` for an expired ID) and `close_document` (wait for the document's in-flight save to finish, then unregister the slot).
  4. Implement `save_document`: inside the document's serial lock, encode `text` in the original encoding:
     - `None`: call `Workspace::write_checked` with the currently known `FileRevision` and `WorkspaceEntryKey`; on success update the baseline, clear `save_error` and `external_change`, and publish `DocumentSaved { document, revision }`; on conflict read the verified disk state into `external_change`, record `save_error`, publish `DocumentSaveFailed` and return `app.conflict`.
     - `SaveResolution::Reload { .. }`: re-read and strictly decode the file, issue a new `DocumentId` replacing the old slot, publish `DocumentReloaded { previous, document }` and return the new `DocumentView`.
     - `SaveResolution::SaveCopy(target)`: write the copy exclusively with `WriteMode::CreateNew`, without changing the baseline or state of the original document session.
     - `SaveResolution::Overwrite { observed_revision }`: `Some(rev)` conditionally overwrites with `WriteMode::Overwrite { expected: Some(rev) }`; `None` exclusively rebuilds a target that has been moved away with `WriteMode::CreateNew` (a file that appears in the meantime still returns `app.conflict`).
  5. Implement `refresh_external_change` (called by `watcher.rs`, re-reading and comparing the revision after the document's serial lock, clearing the old notice when equal, and writing `external_change` and publishing `ExternalChange` when different or missing), `coordinate_entry_change` (pausing and waiting for in-flight writes while `platform_entry.rs` renames/deletes, then updating the path or unregistering the session), `close_all_for_project` (clearing all document sessions when the project closes), and `lock_document_for_replace` / `notify_open_document_replaced` (for U10 full-text replace serial coordination and publishing `ExternalChange`).
- **Caveats and pitfalls**
  - Lock ordering must match `CanvasSlot`: first the document slot serial lock, then the global `State` lock; never perform any `workspace` I/O while holding the `State` lock.
  - A failed `open_document` (including an unsupported encoding or more than 20 MiB) never creates a slot and never modifies the original file bytes.
  - External changes only update `external_change` and publish `ExternalChange`; never automatically overwrite `DocumentView` or silently advance the baseline revision.
- **Logging** Open/close/reload log `logging::info!` (including `document_id`, `encoding`, never the body or the full path); save conflicts and external changes log `logging::warn!` (including `error.code` and `state`).
- **i18n** Produces no UI copy. Codes localized by `ui`: `app.unsupported_text_encoding` (`en`: `"This file is binary or uses an unsupported text encoding."`, `zh-CN`: `"文件为二进制或使用不支持的文本编码。"`), `app.conflict`, `app.not_found`, `workspace.file_too_large`.
- **Tests** In `crates/app/tests/documents.rs` cover:
  - Opening and write-back byte preservation (BOM preserved) for the four encodings UTF-8, UTF-8 BOM, UTF-16 LE (with BOM, including a surrogate pair for a non-BMP character) and UTF-16 BE (with BOM, including a surrogate pair for a non-BMP character); UTF-8 containing `\0`, illegal UTF-8, UTF-16 with an odd byte count, UTF-16 containing a lone surrogate and UTF-16 containing a `\0` code unit (including the UTF-32 LE BOM) are all rejected with `app.unsupported_text_encoding` and the original file bytes are unchanged; more than 20 MiB returns `workspace.file_too_large`.
  - The same file and a case alias (on a case-insensitive filesystem) reuse the same `DocumentId`.
  - Concurrent `save_document` calls execute serially; an external modification causes `app.conflict` and `DocumentSaveFailed`, and separately `Reload` (issuing a new ID and publishing `DocumentReloaded`, with the old ID expiring), `SaveCopy` (exclusive creation without changing the original session) and `Overwrite` (including a second modification conflicting again and exclusive rebuilding after the file was moved away).
  - The file watcher triggers `ExternalChange` (modification and removal), coordination of renaming/deleting an open document's session, and closing the project unregistering all document sessions.
- **Completion criteria** `cargo test -p app --locked --test integration documents::` all pass.

### U6 Project overview, rename, export and canvas arrangement

- **Purpose** Complete the read-only project overview, project display name changes, ZIP export of unopened projects, export file name sanitization, empty canvas creation and background automatic canvas arrangement needed by the project list page and the canvas toolbar.
- **Prerequisites** U1 complete. Read `master:apps/web/src/pages/home/pages/projects/index.vue` (`renameProject`, `exportProject`), `master:apps/web/src/stores/workspace.ts`, `crates/workspace/src/settings.rs` (`ProjectRegistry::rename`, `ProjectEntry::last_opened_at`), `crates/canvas/src/layout.rs` (`CanvasDocument::arrangement_input`, `ArrangementInput::compute`) and `crates/app/src/adapters/project_export.rs` (`validate_target`, `export`).
- **Files**
  - Modify (fill the stub): `crates/app/src/project_overview.rs`.
  - Create: `crates/app/tests/project_overview.rs`.
- **Interfaces**
  - `pub fn project_export_file_name(name: &str) -> String`
  - `AppHandle::project_overview(&self, directory: &Path) -> Result<ProjectOverview, AppError>`
  - `AppHandle::rename_project(&self, directory: &Path, name: &str) -> Result<ProjectSummary, AppError>`
  - `AppHandle::export_registered_project(&self, directory: &Path, target: SaveTarget) -> Result<TaskHandle<ProjectExport>, AppError>`
  - `AppHandle::create_canvas(&self, path: &WorkspacePath) -> Result<CanvasView, AppError>`
  - `AppHandle::arrange_canvas(&self, canvas: &CanvasId, scope: ArrangeScope, measured: Vec<(NodeId, Size)>, available: Option<Size>) -> Result<CanvasChange, AppError>`
- **Steps**
  1. Implement the pure function `project_export_file_name`: replace `<>:"/\|?*` and control characters (`U+0000..=U+001F`, `U+007F..=U+009F`) character by character with `_`, truncate to at most 120 Unicode characters, remove trailing `.` and spaces; if the result is empty, or its first segment (before a `.` or the whole string) matches `con`, `prn`, `aux`, `nul`, `com1`–`com9` or `lpt1`–`lpt9` in ASCII case-insensitive comparison, replace it with `"Openflow"`, and finally append `".zip"`.
  2. Implement `project_overview`: do not acquire the edit lease and do not switch the current project; open `WorkspaceRoot::open(directory)` (mapping a missing directory to `app.not_found`), breadth-first scan `assets/` (at most 4 levels, at most 2000 entries) for the most recently modified supported image file (`png`/`jpg`/`jpeg`/`webp`/`gif`/`avif`/`bmp`) as the absolute `cover` path; scan the project root with the same limits (skipping `assets` and `.agent`) for `.json` files and count canvases with `canvas::is_canvas_header`; set `truncated = true` when any scan hits its limit; take `last_opened_at` (milliseconds) from `ProjectRegistry::recent()`.
  3. Implement `rename_project`: call `ProjectRegistry::rename(directory, name)` (retrying once by reloading on a settings conflict, passing through `workspace.invalid_name` for a blank name and `workspace.not_found` for an unregistered directory); if the directory is the same as the currently open project, update the in-memory `Project::summary` and publish `ProjectChanged(Some(summary))`; then publish `ProjectsChanged`.
  4. Implement `export_registered_project`: first validate `target` (`adapters::project_export::validate_target`) and verify that `directory` exists in `ProjectRegistry::recent()` or equals the currently open project (otherwise return `app.not_found`); register a task and inside the task: if the target is the currently open project, first wait for all in-flight saves of the current project's open canvases and then reuse its `Workspace` to export; otherwise call `WorkspaceRoot::open(directory)` read-only without acquiring the edit lease, call `adapters::project_export::export`, and map `workspace.cancelled` uniformly to `app.cancelled`.
  5. Implement `create_canvas`: require an open project (otherwise `app.no_project`), exclusively write an empty canvas `CanvasDocument::new().to_bytes()?` with `WriteMode::CreateNew`, and on success call `open_canvas(path)` to return a `CanvasView`.
  6. Implement `arrange_canvas`: read the `edit_revision` of the target `CanvasSlot`'s current snapshot together with `document.arrangement_input(scope, measured, available)`; run `ArrangementInput::compute` on a `spawn_blocking` background computation; when it completes, return to the same `CanvasSlot` and verify that the session identity is still valid, then commit once through `apply_canvas(canvas, CanvasCommand::Arrange { expected_revision: edit_revision, arrangement })` (returning `canvas.stale_arrangement` if there was an edit in the meantime).
- **Caveats and pitfalls**
  - `project_overview` and `export_registered_project` (for unopened projects) must never acquire the `try_lock_editing` lease, and must not follow symbolic links while scanning.
  - `project_export_file_name` must handle cases such as `"CON.txt"`, `"aux   "`, `"...."`, and truncating multibyte text at 120 characters without breaking UTF-8 boundaries.
  - `arrange_canvas` must never hold the `CanvasSlot`'s `session` lock during the background computation, to avoid blocking other canvas interactions.
- **Logging** `rename_project`, `create_canvas` and `arrange_canvas` log `logging::info!` (without raw paths, recording only the operation and counts); `export_registered_project` logs task start/success/cancellation/failure together with `task_id`, `entries` and `archive_bytes`.
- **i18n** Produces no UI copy. `StageCode`: `"app.project_export"`. Codes localized by `ui`: `app.not_found`, `app.no_project`, `app.cancelled`, `app.invalid_path`, `app.invalid_file_name`, `workspace.invalid_name`, `workspace.not_found`, `workspace.already_exists`, `canvas.stale_arrangement`.
- **Tests** In `crates/app/tests/project_overview.rs` cover:
  - Table-driven tests for `project_export_file_name` (illegal characters, control characters, truncation at 120 Unicode characters, trailing dots and spaces, all Windows reserved names including with an extension, the empty string).
  - `project_overview`: the cover picks the newest image, canvas counting skips `assets` and `.agent`, the 2000-entry and 4-level truncation sets `truncated`, a missing directory returns `app.not_found`, and no project lock is taken.
  - `rename_project`: renaming an unopened project and the currently open project, publishing `ProjectsChanged` (and `ProjectChanged` as well for the open project), a blank name returning `workspace.invalid_name`, an unregistered directory returning `workspace.not_found`.
  - `export_registered_project`: exporting an unopened registered project (including read-only export while it is also locked by another process), exporting the currently open project waits for unsaved saves first, an unregistered project returns `app.not_found`, cancellation returns `app.cancelled`.
  - `create_canvas` exclusive creation and name collision; `arrange_canvas` committing once normally and being undoable, and a concurrent edit triggering `canvas.stale_arrangement`.
- **Completion criteria** `cargo test -p app --locked --test integration project_overview::` all pass.

### U7 Global asset library and canvas asset conversion

- **Purpose** Provide management of the `<data directory>/assets` global asset library independent of projects, plus the complete loop of putting assets/external files onto a canvas and saving the output of selected canvas nodes to the asset library.
- **Prerequisites** U1 complete. Read `master:apps/server/src/utils/assets/index.ts` (`getAssetsDirectory`, `writeAssetFile`, `createAssetDirectory`, `moveAsset`, `removeAsset`, `importAssetFile`, `queryAssets`), `master:apps/server/src/routes/assets/list.ts`, `master:apps/web/src/pages/workspace/panels/canvas/canvasDrop.ts` (`importCanvasSource`, `importCanvasFiles`, `getCanvasFileType`), `master:packages/nodeScaffold/src/workspaceFiles.ts` (`uploadNodeFile`) and `master:apps/web/src/pages/workspace/panels/canvas/components/assetLibrary.vue` (`saveAsset`, `uploadFiles`); check `crates/workspace/src/directories.rs` (`Workspace::open_directory_root`, `Workspace::list_page`, `DirectoryPageRequest`) and `crates/workspace/src/operations.rs` (`import_external`, `prepare_deletion`, `remove`, `rename`, `create_directory`).
- **Files**
  - Modify (fill the stub): `crates/app/src/asset_library.rs`.
  - Create: `crates/app/tests/asset_library.rs`.
- **Interfaces**
  - `AssetPath::{root, parse, as_str}`
  - `AppHandle::list_assets(&self, directory: &AssetPath, query: AssetQuery) -> Result<AssetPage, AppError>`
  - `AppHandle::asset_file_source(&self, path: &AssetPath) -> Result<AssetFileSource, AppError>`
  - `AppHandle::import_assets(&self, sources: Vec<PathBuf>, directory: AssetPath) -> Result<TaskHandle<AssetImportReport>, AppError>`
  - `AppHandle::create_asset_directory(&self, path: &AssetPath) -> Result<(), AppError>`
  - `AppHandle::rename_asset(&self, from: &AssetPath, to: &AssetPath) -> Result<(), AppError>`
  - `AppHandle::delete_asset(&self, path: &AssetPath, recursive: bool) -> Result<(), AppError>`
  - `AppHandle::add_asset_to_canvas(&self, canvas: &CanvasId, assets: Vec<AssetPath>, position: Point) -> Result<CanvasImportReport, AppError>`
  - `AppHandle::import_files_to_canvas(&self, canvas: &CanvasId, sources: Vec<PathBuf>, position: Point) -> Result<CanvasImportReport, AppError>`
  - `AppHandle::save_selection_to_assets(&self, canvas: &CanvasId, request: SaveToAssets) -> Result<AssetSaveReport, AppError>`
- **Steps**
  1. Encapsulate asset library root access: on first use, create `<data directory>/assets` through the data directory root's `Workspace::create_directory("assets")`, then call `Workspace::open_directory_root` to obtain an independent root; `AssetPath::parse` reuses `WorkspacePath::parse` (an empty string means the root; absolute paths, `..` and reserved names are rejected, and failures pass through `workspace.invalid_path`). Using the root directory for `rename_asset` or `delete_asset` returns `workspace.protected`.
  2. Implement `list_assets`:
     - With no query text, call `Workspace::list` to obtain the direct children, filter by `AssetTypeFilter` and sort by `AssetSort` (directories first; `Name` ascending by name, `ModifiedNewest` descending by modification time via `stat`, `Size` descending by file byte size via `stat` with directories having no size; ties break by ascending name), returning at most 5000 entries per directory and setting `truncated`.
     - With query text, call `Workspace::list_page` for recursive search (at most 50 entries per page, at most 2000 entries scanned, at most 64 levels, case-insensitive substring matching), returning only files filtered by `AssetTypeFilter`, and passing through `workspace.stale_cursor` when the cursor has expired.
  3. Implement `asset_file_source`: verify the target is a regular file and return the canonical absolute path, size, MIME type and modification time (milliseconds).
  4. Implement `import_assets`: register a task and inside the async task import each of `sources` into `directory` through `Workspace::import_external` (single-file limit 100 MiB); on a target name collision, automatically append ` (1)`, ` (2)` and so on with exclusive creation, never overwriting; a single failure is recorded in `failed` without interrupting the rest; after cancellation the already imported files are kept, and progress is reported through `StageCode` `"app.asset_import"`.
  5. Implement `create_asset_directory`, `rename_asset` (returning `app.asset_move_into_self` when the target is inside the source directory's own subtree, and passing through `workspace.already_exists` when the target exists) and `delete_asset` (a non-empty folder requires `recursive == true`, executed through `prepare_deletion` + `remove`).
  6. Implement `add_asset_to_canvas` and `import_files_to_canvas`: require an open project and that `canvas` belongs to the current project; classify by extension and MIME into image/audio/video/text (others return `app.asset_unsupported_type`) and verify that the corresponding `remote-<kind>Node` is available (otherwise `app.node_type_unavailable`); copy media files to the project's `assets/<node ID>/<UUID>.<extension>` and build the `outputs` data, and read text files into an embedded `textSnapshot`; for several files, offset each item by 32 px in X and Y from `position`, and submit all successful items as a single `CanvasCommand::Batch` entering one undo step; if an item fails, clean up the files already copied for that item and record only the file name (not the full path) in `failed`, and when everything fails return the first error.
  7. Implement `save_selection_to_assets`: read the output of the selected canvas nodes, copy media output to the asset library through `workspace`, and write text output as a file; when `request.output_id` is `Some(id)`, export only that output item of a multi-output node (a missing one is recorded in `failed`), and when it is `None`, export all usable outputs of the selected nodes; a single output uses `request.file_name`, and in batch mode names are taken from the node's `label` with ` (n)` appended on collision and exclusive creation (no overwriting), with conflicts reported as single-item failures.
- **Caveats and pitfalls**
  - No asset library read or write publishes `AppEvent` (the specification states that `ui` re-lists after an operation completes).
  - When `rename_asset` decides subtree membership on a case-insensitive filesystem, it must compare path segments in a unified case, preventing a case change from bypassing `app.asset_move_into_self`.
  - If the `CanvasCommand::Batch` submission of `add_asset_to_canvas` / `import_files_to_canvas` fails, it must make a best effort to clean up the media files already written into the project by this call, avoiding orphan files.
- **Logging** The import task logs `logging::info!(task_id = %id, imported, failed, "assets imported")`; create/move/delete/put-onto-canvas/save-to-library log `logging::info!` (only counts and operation names, not full paths or file content); single-item failures log only `error.code` at `warn` level.
- **i18n** Produces no UI copy. `StageCode`: `"app.asset_import"`. Codes localized by `ui`: `app.asset_move_into_self` (`en`: `"Cannot move a folder into itself."`, `zh-CN`: `"不能将文件夹移入其自身子目录。"`), `app.asset_unsupported_type` (`en`: `"Unsupported file type for canvas."`, `zh-CN`: `"该文件类型无法放入画布。"`), `app.node_type_unavailable` (`en`: `"Required node type is unavailable."`, `zh-CN`: `"画布缺少承载该文件的节点类型。"`), `app.no_project`, `app.not_found`, `workspace.invalid_path`, `workspace.protected`, `workspace.stale_cursor`, `workspace.already_exists`.
- **Tests** In `crates/app/tests/asset_library.rs`, use a temporary asset directory (containing multi-level asset samples modeled on `master`) to cover:
  - The three `list_assets` sorts (`Name`, `ModifiedNewest`, `Size`), type filtering, 5000-entry truncation, pagination with query text and cursor expiry (`workspace.stale_cursor`).
  - `import_assets` name collision suffixing ` (1)`/` (2)`, a single item over 100 MiB failing without affecting others, and cancellation keeping already imported items.
  - `create_asset_directory`, `rename_asset` moving into its own subtree returning `app.asset_move_into_self`, renaming/deleting the root directory returning `workspace.protected`, and the recursive and non-recursive rules of `delete_asset`.
  - `add_asset_to_canvas` and `import_files_to_canvas`: the four node types and `outputs`/`textSnapshot` for image/audio/video/text, the on-disk path `assets/<node ID>/<UUID>.<extension>`, the 32 px offset, a single undo step, and cleanup of copied files when a single item fails.
  - `save_selection_to_assets`: a single item with a given file name, precise saving of the selected output of a multi-output node through `with_output_id`, batch name suffixing, and no overwriting on name collision.
- **Completion criteria** `cargo test -p app --locked --test integration asset_library::` all pass.

### U8 Canvas run orchestration, quoting and cost confirmation

- **Purpose** Orchestrate canvas node generation in connection topological order, provide media quote caching and over-threshold cost approval, and automatically resume unfinished `data.mediaTask` entries when a canvas opens.
- **Prerequisites** U1 complete. Read `master:packages/nodeShared/src/useNodeGeneration.ts` (`useNodeGeneration`), `master:apps/web/src/lib/mediaCostReminder.ts` (`confirmMediaCost`), `master:packages/nodes/textNode/src/index.vue` (`generateText`), `master:apps/server/src/utils/ai/index.ts` and `master:apps/server/src/utils/media/generation.ts`; check `PriceRequest`, `PriceReference`, `ProviderPrice`, `quote_total`, `TextRequestLimits::node_generation()` and `MediaClient::price` in `crates/providers/src/contracts.rs`.
- **Files**
  - Modify (fill the stub): `crates/app/src/canvas_run.rs`.
  - Create: `crates/app/tests/canvas_run.rs`.
- **Interfaces**
  - `AppHandle::run_canvas(&self, canvas: &CanvasId, scope: RunScope) -> Result<TaskHandle<CanvasRunOutput>, AppError>`
  - `AppHandle::node_run_states(&self, canvas: &CanvasId) -> Result<Vec<(NodeId, NodeRunState)>, AppError>`
  - `AppHandle::quote_generation(&self, request: GenerationRequest, fresh: bool) -> Result<TaskHandle<Option<ProviderPrice>>, AppError>`
  - `pub(crate)` internal coordination functions: `cancel_for_canvas`, `cancel_all_for_project`, `resume_pending_node_tasks`.
- **Steps**
  1. Implement `quote_generation`: build a `PriceRequest` from the `GenerationRequest` containing only metadata (`mime_type`, `size_bytes`, dimensions/duration, etc., never inlining file bytes); check the `Shared` quote cache (at most 500 entries, keyed by `provider_id`, `connection_revision`, `model`, `kind`, normalized arguments and reference metadata) for a hit (successes cached 30 s, failures 5 s, `fresh == true` skips the cache); on a miss, register a task and call `MediaClient::price` with an 8 s timeout (supporting cancellation and the `#[cfg(feature = "test-support")]` double); cancellation does not write the failure cache.
  2. Implement `run_canvas` synchronous pre-validation: confirm the canvas belongs to the current project; collect the subgraph nodes according to `RunScope` (`Node`, `Downstream`, `All`) and run a Kahn topological sort, returning `app.canvas_cycle` before returning the handle if a cycle is detected; for `RunScope::Node(id)`, an unrunnable target (such as a static media node, a text node without `prompt` or `model`, or a group/unassembled plugin node) returns `app.node_not_runnable`, and one already running returns `app.node_running`; within a multi-node scope, already running nodes are recorded as `NodeRunState::Blocked`.
  3. Implement the topological executor: at most 4 nodes in flight per layer (`tokio::sync::Semaphore::new(4)`); for each node collect incoming edge references ordered by `data.referenceOrder.in` (unlisted ones appended, mapped to `{{ref N}}`), verify the types and non-empty content (a missing input, or an upstream failure/no output, records `Failed(app.node_input_missing)` and blocks downstream; when the upstream is `ResultUnknown`, the downstream is recorded as `Blocked`); stop only the downstream of failed/unknown nodes while independent branches continue.
  4. Implement the node execution branches:
     - `remote-textNode`: resolve the text model by `model`, validate with `TextRequestLimits::node_generation()`, call `TextClient::stream` (or the test double), accumulate the body in a stream, submit at most one `CanvasCommand::PatchNodeData` every 250 ms to update the preview, and at the end write `assets/<node ID>/content.md` through `workspace` and submit the final `textPath`, then set `Succeeded`.
     - `remote-imageGenerationNode`, `remote-videoGenerationNode`, `remote-audioGenerationNode`: before submission, run cost confirmation serially per provider — read `["settings", "mediaCostReminders", <provider>]` from `SettingsStore` (with a top-level `mediaCostReminders.<provider>` fallback, defaulting to `enabled: true, amount: 30.0`); when enabled, call `quote_generation` and take `total_amount.or_else(|| providers::quote_total(&price.price, &price.tips))`; when the total is strictly greater than the reminder value, register an `ApprovalRequest::GenerationCost` through `register_generation_cost_approval` (a multi-segment task merges its totals and asks only once); confirmations for the same provider queue in order, re-reading the latest reminder value before each confirmation; after approval call `generate` with `GenerationRequest::with_target(canvas, node)`, update `data.mediaTask`, and set `Succeeded` after the artifacts are written, attached and saved; deny or abort sets `Cancelled` and blocks downstream; when quoting fails or the total cannot be resolved, submit directly without asking.
     - Unrunnable nodes are recorded as `Skipped`.
  5. Implement state synchronization and lifecycle: on every node state change, update the `node_run_states` table in the canvas session and publish `NodeRunChanged` through `emit_node_run_progress` (progress-only changes go through 50 ms coalescing); implement the O(1) `node_run_states`; implement `cancel_for_canvas` and `cancel_all_for_project` (cancelling all in-flight runs and node tasks); implement `resume_pending_node_tasks` (when a canvas opens, scan `data.mediaTask` for task IDs that are not terminal or not attached and hand them to `resume_generation`).
- **Caveats and pitfalls**
  - Cost confirmations for the same provider must be serial, and the next confirmation must re-read `["settings", "mediaCostReminders", <provider>]` from `SettingsStore` (including the top-level fallback) before proceeding, ensuring that the user's "don't remind again" or modified threshold in the first confirmation takes effect immediately.
  - Cancelling a `TaskHandle<CanvasRunOutput>` must cancel all unfinished subtasks (text streams and media waits) and pending `GenerationCost` approvals, and still return a `CanvasRunOutput` recording each node's final state to the caller.
  - The streaming `PatchNodeData` throttle (250 ms) of `TextRequest` must flush the final write immediately and clear the timer when the canvas run is cancelled or the stream ends.
  - Before passing reference media to `providers`, verify the size is ≤ 100 MiB and the MIME type matches the port type.
- **Logging** Open a `task_id` span in `run_canvas` and log start/end/cancellation with `logging::info!` (fields: `task_id`, `node_count`, `succeeded`, `failed`, `cancelled`, `blocked`); node failures and quote failures log `logging::warn!` (fields: `task_id`, `node_id`, `error.code`, never prompts or bodies); `quote_generation` logs cache hits and duration (`debug`).
- **i18n** Produces no UI copy. `StageCode`: `"app.canvas_run"`, `"app.media_quote"`. Codes localized by `ui`: `app.canvas_cycle` (`en`: `"Canvas connections contain a cycle."`, `zh-CN`: `"画布连线存在环，无法按依赖顺序运行。"`), `app.node_not_runnable` (`en`: `"This node cannot be run."`, `zh-CN`: `"该节点不可运行或缺少必要配置。"`), `app.node_running` (`en`: `"This node is already running."`, `zh-CN`: `"该节点已在运行中。"`), `app.node_input_missing` (`en`: `"Referenced upstream input is missing."`, `zh-CN`: `"引用的上游输入内容为空或不可用。"`), `app.cancelled`, `app.not_found`.
- **Tests** In `crates/app/tests/canvas_run.rs`, use fake text and fake media providers to cover:
  - Topological order for the three scopes `Node`/`Downstream`/`All`, cycle rejection returning `app.canvas_cycle`, errors for unrunnable and running single nodes (`app.node_not_runnable`, `app.node_running`), and same-layer concurrency strictly ≤ 4.
  - Failures and `ResultUnknown` blocking only downstream without blocking independent branches, an upstream without output returning `app.node_input_missing`, two concurrent runs not submitting the same node twice, and cancelling a run or closing the canvas cancelling in-flight nodes.
  - `quote_generation` 30 s success cache / 5 s failure cache / 500-entry eviction / `fresh: true` bypass / 8 s timeout / cancellation not entering the cache.
  - `ApprovalRequest::GenerationCost`: below the threshold no question is asked, a failed quote means no question, approval submits, deny/abort sets `Cancelled` and blocks downstream, and confirmations for the same provider are ordered and use the updated new threshold.
  - Text node streaming writes `assets/<node>/content.md`, reopening the canvas automatically calls `resume_generation` to recover an unfinished `data.mediaTask`, and `node_run_states` is fully restored after re-subscription.
- **Completion criteria** `cargo test -p app --locked --test canvas_run` all pass.

### U9 UI test support

- **Purpose** Under the `test-support` feature, provide `ui` integration tests with an offline application test harness that records calls and automatically isolates temporary directories, plus scripted text/media providers.
- **Prerequisites** U1 complete. Check all signatures of `#[cfg(feature = "test-support")] pub mod test_support` in the [app module specification](../../architecture/modules/app.md#provided), and the test assembly notes in the [ui module specification](../../architecture/modules/ui.md#requirements-for-other-modules).
- **Files**
  - Modify (fill the stub): `crates/app/src/test_support.rs`.
  - Create: `crates/app/tests/test_support_smoke.rs`.
- **Interfaces** `RecordingPlatformPorts`, `ScriptedTextStep`, `ScriptedTextProvider`, `ScriptedMediaProvider` and `TestAppHarness` inside `#[cfg(feature = "test-support")] pub mod test_support`, plus the re-export `providers::{ProviderError, TextEvent, TextRequest}` (full signatures in the [app specification](../../architecture/modules/app.md#provided)).
- **Steps**
  1. Implement `RecordingPlatformPorts`: keep preset response queues or defaults for `select_directory`/`select_file`/`select_save_file`/`confirm`/`clipboard` in an internal `Arc<Mutex<...>>`, and record the arguments of every `reveal`, `open_url`, `notify`, `confirm` and `clipboard.write_text` call; `ports(&self) -> PlatformPorts` constructs the complete `PlatformPorts`.
  2. Implement `ScriptedTextProvider` and `ScriptedTextStep`: maintain a `VecDeque<ScriptedTextStep>` response queue, a configurable `Vec<DiscoveredModel>` and a record of received `TextRequest`s; for U1 to call in `adapters/model_stream.rs` and U4 in `provider_settings.rs` (under `#[cfg(feature = "test-support")]`).
  3. Implement `ScriptedMediaProvider`: implement the `providers::MediaProviderPlugin` trait, return preset generation results/errors and configurable quotes and balances from queues, and record all `MediaRequest`s; for U1 to inject in `media_generation.rs` and under the U4/U8 media client assembly.
  4. Implement `TestAppHarness`: create isolated temporary `data_directory` and `installation_directory` (holding `tempfile::TempDir`, cleaned up on `Drop`), construct a test `LogConfig` and `AppConfig`, start the real `App::start`, and provide `handle()`, `data_directory()`, `installation_directory()`, `ports()`, `install_text_provider()`, `install_media_provider()` and `shutdown()`.
- **Caveats and pitfalls**
  - The whole of `crates/app/src/test_support.rs` compiles only under `#[cfg(feature = "test-support")]`; the default-feature build must not reference any symbol in it or `tempfile`.
  - `TestAppHarness::start` must work with or without an existing Tokio runtime (if the caller is already inside a Tokio runtime, reuse `Handle::current()` automatically; never block a Tokio worker thread in `Drop`).
  - Avoid `unwrap` or `expect` in `test_support.rs`, even if only used for test support — it is still `app` library code and subject to `--deny warnings` and the repository code conventions check.
- **Logging** No new business logging (reusing the existing logging of `App::start`/`shutdown` and the business modules; test logs go to an isolated log directory inside the temporary directory).
- **i18n** No i18n (test doubles produce no UI text; errors return `AppError` or `ProviderError` directly).
- **Tests** In `crates/app/tests/test_support_smoke.rs` (gated with `#![cfg(feature = "test-support")]`) cover:
  - `TestAppHarness::start` and `start_with_ports` starting up, creating a project, operating a canvas and shutting down cleanly.
  - `RecordingPlatformPorts` recording `open_url`, `reveal_project_entry` and `select_save_file` and returning preset results.
  - `ScriptedTextProvider` and `ScriptedMediaProvider` injection and request recording (model stream stepping, error injection, scripted generation/quote/balance responses).
- **Completion criteria** `cargo test -p app --features test-support --locked --test integration test_support_smoke::` passes, and `cargo build -p app --locked` (without `test-support`) compiles without linking `tempfile`.

### U10 Project full-text search and replace

- **Purpose** Give the document workspace literal substring full-text search over the current project's on-disk text (with skip rules, four hard limits and partial results on cancellation) and per-file revision-validated batch replace (including serial coordination with open document sessions).
- **Prerequisites** U5 merged. Reuse the codec and document serial lock interfaces of `documents.rs`. Read `master:apps/web/src/pages/workspace/panels/document/components/workspaceSearch.vue` (`findMatches`, `search`, `replaceSelected`, `isCanvasText`) and `master:apps/web/src/pages/workspace/panels/document/index.vue` (`replaceSearchFile`); check the [app specification project full-text search and replace](../../architecture/modules/app.md#project-full-text-search-and-replace).
- **Files**
  - Modify (fill the stub): `crates/app/src/text_search.rs`.
  - Create: `crates/app/tests/text_search.rs`.
- **Interfaces**
  - `AppHandle::search_project_text(&self, request: TextSearchRequest) -> Result<TaskHandle<TextSearchReport>, AppError>`
  - `AppHandle::replace_project_text(&self, request: TextReplaceRequest) -> Result<TaskHandle<TextReplaceReport>, AppError>`
- **Steps**
  1. Before `search_project_text` returns the handle, verify that the application is available, a project is currently open (otherwise `app.no_project`) and `request.query` is non-empty (otherwise `app.invalid_search_query`); register a task and bind the project ID, ensuring that switching/closing the project cancels it automatically.
  2. Implement the breadth-first search loop: the queue starts with `WorkspacePath::parse("")`; each level obtains entries through `Workspace::list` and processes them in path lexicographic order; skip directories named `.agent` (ASCII case-insensitive); skip by the known binary extension list and increment `skipped_binary`; call `Workspace::read_limited(path, 2 * 1024 * 1024, &cancel)` (exceeding the limit increments `skipped_large`) and strictly decode with `documents::decode_text_bytes` (containing `\0` or an unsupported encoding increments `skipped_binary`); for `.json` files, skip canvases using `canvas::is_canvas_header` plus a top-level JSON check and increment `skipped_canvas`.
  3. Enforce the four hard limits: list at most 1000 directories (`TextSearchLimit::DirectoryCap`), check at most 1000 files (`FileCap`), read at most 20 MiB of decoded text in total (`BytesCap`), and collect at most 500 matches in total (`MatchCap`); when a single file reaches the remaining match limit, set that file's `exceeded_cap = true`.
  4. Implement literal substring matching: both case-sensitive and Unicode case-folding modes, ensuring that `match_range` falls precisely on UTF-8 character boundaries of the original text, computing 1-based `line` and `column` and a `TextMatchSnippet` with at most 60 / 100 characters before and after (not crossing line breaks, removing a trailing `\r`, adding `…` at truncation points). A single-directory/single-file I/O failure increments `read_failures` and keeps only the first 5 `TextSearchReadError`s. On cancellation, stop traversal, record the task state as `TaskState::Cancelled`, and have `TaskHandle::result()` return `Ok(report)` with `report.cancelled() == true`.
  5. Implement `replace_project_text`: before returning the handle, verify an open project (`app.no_project`) and a non-empty `query` (`app.invalid_search_query`); register a task and process files serially in request order:
     - Check cancellation and project ownership before processing; if already stopped, mark the file and all remaining files as `ReplaceFileOutcome::NotProcessed`, set `stopped = true`, record the task as `TaskState::Cancelled` and return `Ok(report)` (without rolling back already written files).
     - Verify the file is not a canvas JSON, is not marked `exceeded_cap`, and that `expected_matches` is non-empty with strictly increasing, non-overlapping ranges (otherwise `ReplaceFileOutcome::Failed(app.replace_mismatch)`).
     - If the path matches an open document session, operate inside that document's serial lock through `documents::lock_document_for_replace`.
     - Read the disk snapshot through `Workspace::read_limited`: a missing file or a revision different from `expected_revision` returns `SkippedConflict { current_revision }`; decode and verify that every `expected_match` range falls on legal UTF-8 boundaries and that the slice equals `expected_text` (otherwise `SkippedMismatch`); splice the replacement text in reverse order or by segments, encode in the original `TextEncoding` through `documents::encode_text_bytes` and call `Workspace::write_checked` (binding `expected_revision` and `WorkspaceEntryKey`); a write conflict returns `SkippedConflict`, success returns `Replaced { count, revision }`, and for matching open documents call `documents::notify_open_document_replaced` to publish `ExternalChange`.
- **Caveats and pitfalls**
  - In case-insensitive matching, some Unicode characters (such as `İ`, `ß`) change byte length after case folding; you must map character indices back to the exact UTF-8 byte range in the original text, and must never slice the original text using byte offsets of the folded string.
  - If a single file being searched exceeds the 20 MiB cumulative threshold, stop traversal and do not include that file in `scanned_files` or the result list.
  - Once a single-file replace has entered `Workspace::write_checked`, it must not be cancelled mid-write leaving a half-written file; wait for that atomic write to finish before checking the cancellation flag to stop later files.
  - Use U5's real document sessions to verify the coordination path with open documents; U12 will re-verify with other business modules in integration.
- **Logging** Search and replace log start, end and cancellation with `logging::info!` inside a `task_id` span (only counts, limit kinds, duration and `stopped`/`cancelled`, never query text, replacement text, match snippets or raw file names); single-file read/replace failures log `logging::warn!` with only `error.code`.
- **i18n** Produces no UI copy. `StageCode`: `"app.text_search"`, `"app.text_replace"`. Codes localized by `ui`: `app.no_project`, `app.invalid_search_query` (`en`: `"Search query cannot be empty."`, `zh-CN`: `"搜索文本不能为空。"`), `app.replace_mismatch` (`en`: `"File cannot be replaced or match range is invalid."`, `zh-CN`: `"该文件不支持替换或匹配范围无效。"`), `app.cancelled`.
- **Tests** In `crates/app/tests/text_search.rs` cover:
  - Literal matching (regular expression metacharacters `.*+?[]()` are not interpreted as a regular expression), case-sensitive/insensitive matching (accurate `line`/`column`/`match_range`/`snippet` with multibyte UTF-8 and Unicode case folding).
  - Skipping `.agent/`, known binary extensions, files containing `\0`, illegal UTF-8, files over 2 MiB and canvas JSON, asserting that each count is accurate.
  - The four hard limits of 1000 directories / 1000 files / 20 MiB of text / 500 matches, `truncated`, `limit_reached` and the per-file `exceeded_cap`; read failure counts and keeping at most the first 5 `read_errors`; cancellation returning partial results with `cancelled == true` and the task terminal state being `TaskState::Cancelled`.
  - A successful replace preserves the UTF-8 BOM; multi-file serial replacement; revision drift returns `SkippedConflict`; text drift returns `SkippedMismatch`; canvas JSON / `exceeded_cap` / overlapping ranges return `Failed(app.replace_mismatch)`; cancellation mid-way does not roll back written files and the remaining files are `NotProcessed`.
- **Completion criteria** `cargo test -p app --locked --test integration text_search::` all pass.

### U11 Personalization documents, local memory and node tool permissions

- **Purpose** Implement the sole safe read, write and delete entry points for `AGENTS.md` and `memories/memory.md` in the data directory, unify `SkillCatalog` onto the same data source and the `personalization.memoryEnabled` switch, and filter node tools in `ToolProvider` by `agentNodeTools`.
- **Prerequisites** U1 complete. Read `master:apps/server/src/utils/personalization.ts` (`readDocument`, `saveDocument`, `isMemoryEnabled`, `maxDocumentLength`), `master:apps/server/src/routes/settings/personalization/{get,save}.ts`, `master:apps/server/src/agent/runtime/resources.ts` (`createAgentResources`), `master:apps/web/src/components/settings/panels/personalization/index.vue` (`deleteMemory`), `master:packages/tools/canvas/src/runtime.ts` (`nodeToolPermissionsSchema`, `isNodeToolAllowed`) and `master:apps/web/src/stores/settings.ts` (`agentNodeTools`); check `crates/app/src/adapters/skill_catalog.rs` and `crates/app/src/adapters/tool_provider.rs`.
- **Files**
  - Modify (fill the stub): `crates/app/src/personalization.rs`.
  - Modify: `crates/app/src/adapters/skill_catalog.rs` (read `<data directory>/AGENTS.md` through `personalization` to populate `PromptResources::global_instructions`, and decide whether to read `<data directory>/memories/memory.md` into `PromptResources::memory` according to the settings path `["settings", "personalization", "memoryEnabled"]` with a top-level fallback).
  - Modify: `crates/app/src/adapters/tool_provider.rs` (based on the `handle: Weak<Shared>` injected by U1, implement parsing of `["settings", "agentNodeTools"]` with a top-level fallback and the node tool filtering logic, and wire it into `AppToolProvider::tools`).
  - Create: `crates/app/tests/personalization.rs`.
- **Interfaces**
  - `AppHandle::personalization_document(&self, target: PersonalizationDocument) -> Result<PersonalizationSnapshot, AppError>`
  - `AppHandle::save_personalization_document(&self, target: PersonalizationDocument, expected: &PersonalizationRevision, text: String) -> Result<PersonalizationSnapshot, AppError>`
  - `AppHandle::delete_local_memory(&self) -> Result<(), AppError>`
  - `pub(crate)` helpers: `read_personalization_for_prompt` (reused by `skill_catalog.rs`), `is_node_tool_allowed` (for filtering in `tool_provider.rs`).
- **Steps**
  1. In `crates/app/src/personalization.rs` map `PersonalizationDocument::Agents` → `"AGENTS.md"` and `PersonalizationDocument::Memory` → `"memories/memory.md"`, and perform all reads and writes through `WorkspaceRoot::open(&self.0.data_directory)` and `Workspace::new(root)`.
  2. Implement `personalization_document`: before reading, call `Workspace::read_limited(path, 20_000 * 4 + 3, &cancel)`; when absent return `content = ""`, `exists = false`, `revision = PersonalizationRevision::missing()`; an oversized byte count maps to `app.document_too_large`, and symbolic links and non-regular files pass through `workspace.symlink_rejected`/`workspace.unsupported_entry`; strict `String::from_utf8` (failure returns `app.invalid_utf8`), strip the leading `\u{feff}`, and verify `chars().count() <= 20_000` (exceeding returns `app.document_too_large`).
  3. Implement `save_personalization_document`: serialized inside the `Shared` personalization write lock; first strip a leading `\u{feff}` and verify `chars().count() <= 20_000` (exceeding returns `app.document_too_large`); before saving `Memory`, ensure the directory exists through `Workspace::create_directory("memories")` (passing through `workspace` errors on a symbolic link); when `expected.file()` is `None` use `WriteMode::CreateNew` (an existing file maps to `app.conflict`), and when it is `Some(rev)` use `WriteMode::Overwrite { expected: Some(rev.clone()) }` (a revision conflict or missing target maps to `app.conflict`); return the new `PersonalizationSnapshot`.
  4. Implement `delete_local_memory`: inside the personalization write lock, check `<data directory>/memories/memory.md` and return `Ok(())` idempotently when it does not exist; when it exists, verify it is a regular file and delete it through `Workspace::prepare_deletion` + `remove`, leaving `AGENTS.md` untouched.
  5. Update `crates/app/src/adapters/skill_catalog.rs`: keep the project root `.agent/AGENTS.md`/`AGENTS.md` → `PromptResources::instructions` and skill scanning; always call `personalization` to read `<data directory>/AGENTS.md` → `global_instructions`; read the settings path `["settings", "personalization", "memoryEnabled"]` (with a top-level `personalization.memoryEnabled` fallback, default `true`), setting `memory = None` when it is `false`, and calling `personalization` to read `<data directory>/memories/memory.md` when it is `true` (`Some(text)` when non-blank); when any global personalization file fails validation, log `logging::warn!` (only `error.code`) and omit that item without interrupting the conversation.
  6. Update `crates/app/src/adapters/tool_provider.rs`: use the `self.handle: Weak<Shared>` injected into `AppToolProvider` by U1 (no change to `run_admission.rs` needed) to read the settings path `["settings", "agentNodeTools"]` from `SettingsStore` while collecting tools at run start (with a top-level `agentNodeTools` fallback; `allowImage`/`allowVideo`/`allowAudio` default to `true`; `imageToolNames`/`videoToolNames`/`audioToolNames` hold at most 100 items each, validating each item against `^[a-z][a-zA-Z0-9]{0,63}$`, ignoring over-limit or invalid entries); for each candidate tool name, strip the optional leading `node:` and filter the built-in `generateImage`/`generateVideo`/`generateAudio` and the corresponding additional lists according to the three switches.
- **Caveats and pitfalls**
  - The length limit is 20 000 Unicode scalar values (`chars().count()`), not bytes; the BOM does not count toward the 20 000 character limit and is not written back after saving.
  - Setting `["settings", "personalization", "memoryEnabled"]` to `false` must never delete `memories/memory.md`; after turning it back on, the existing memory is immediately usable.
  - The settings key path must be `["settings", "agentNodeTools"]` (with a top-level `agentNodeTools` fallback when reading, consistent with the storage key in `master:apps/web/src/stores/settings.ts`; do not mistakenly use the computed property variable name in that file); if the settings object is corrupt or a field has the wrong type, never panic, and a switch explicitly set to `false` must never be loosened.
- **Logging** Read/save/delete log `logging::info!(target = ..., exists, "personalization document updated")`; save conflicts and `SkillCatalog` degradation log `logging::warn!` (only `error.code` and the target category; never document content, memory content or absolute paths).
- **i18n** Produces no UI copy. Codes localized by `ui`: `app.document_too_large` (`en`: `"Document exceeds the 20,000-character limit."`, `zh-CN`: `"个性化文档不能超过 20,000 个字符。"`), `app.conflict`, `app.invalid_utf8`, `workspace.symlink_rejected`, `workspace.unsupported_entry`.
- **Tests** In `crates/app/tests/personalization.rs` cover:
  - `AGENTS.md` and `memories/memory.md` missing treated as empty (`exists() == false`), first and second saves, stripping the UTF-8 BOM, exactly 20 000 multibyte Unicode characters succeeding and 20 001 characters returning `app.document_too_large`, illegal UTF-8 returning `app.invalid_utf8`.
  - On Unix, symbolic links (`AGENTS.md`, the `memories` directory, `memories/memory.md`) and directories replacing files are rejected; the missing sentinel returns `app.conflict` when a file was externally created, and a stale revision save returns `app.conflict` without overwriting the disk content.
  - `delete_local_memory` deletes the memory while `AGENTS.md` is fully preserved, and repeated calls return `Ok(())` idempotently.
  - `SkillCatalog::load` integration: `AGENTS.md` populates `global_instructions`, `memories/memory.md` populates `memory`, disabling through `SettingsPatch::default().with_path(vec!["settings".into(), "personalization".into(), "memoryEnabled".into()], Value::Bool(false))` makes `memory` `None` while the disk file remains, and a corrupt file degrades without blocking.
  - `ToolProvider` integration: `["settings", "agentNodeTools"]` allows everything by default; through `SettingsPatch::with_path`, turning off `allowImage`/`allowVideo`/`allowAudio` blocks `generateImage`/`generateVideo`/`generateAudio` (with or without the `node:` prefix) and the corresponding additional names respectively; a top-level `agentNodeTools` fallback is honored; invalid names and redundant entries beyond 100 are ignored.
- **Completion criteria** `cargo test -p app --locked --test integration personalization::` all pass.

### U12 Merge review and overall acceptance

- **Purpose** After merging the changes from U2–U11, verify cross-module cooperation, 100% consistency between the contract and the documentation, dependency boundaries and a warning-free build.
- **Prerequisites** U2–U11 all complete and passing their own tests.
- **Files** Review the whole worktree diff and, where necessary, add cross-task integration assertions in `crates/app/tests/` (without modifying any public contract unless `docs/architecture/modules/app.md` is updated in the same change).
- **Interfaces** No new public interface; compare `crates/app/src/contracts.rs` with the [app module specification](../../architecture/modules/app.md#contracts) item by item.
- **Steps**
  1. Merge the U2–U11 changes, confirm there are no file conflicts, and confirm that `crates/app/src/contracts.rs` and `docs/architecture/modules/app.md` agree word for word on every re-export, method signature, enum variant, builder, error code and the `test-support` module.
  2. Verify the cross-task integration scenarios:
     - U3 + U7: `mention_candidates(MentionScope::Assets { .. })` and `resolve_mention(MentionCandidateRef::AssetFile { .. })` pass end to end.
     - U5 + U10: `replace_project_text` replacing an open document (including preservation of UTF-8 BOM and UTF-16 LE/BE encodings) goes through the same serial lock and publishes `ExternalChange`, protecting unsaved buffers.
     - U2 + U8: progress of a large canvas run is coalesced over 50 ms, and `GenerationCost` approvals go through `pending_approval`/`answer_approval`.
     - U4 + U8 + U9: `TestAppHarness` injecting `ScriptedTextProvider`/`ScriptedMediaProvider` runs `discover_text_models`, `media_balance`, `quote_generation` and `run_canvas` end to end.
  3. Run a code-review-skill review on the complete diff, focusing on lock ordering, safety of calls from non-Tokio threads, key redaction, symbolic links and path escapes, absence of comments in code, and absence of `unwrap`/`panic!`/`unsafe` outside tests, and fix every finding.
  4. Run all commands under **UI support overall acceptance** below in order, and use `cargo metadata` to verify that `app` has no `gpui`, `ui` or `library/*` dependencies and that the default features exclude `tempfile`.
- **Caveats and pitfalls**
  - Both build and test configurations must be verified: default features and `--features test-support`, ensuring no feature gating is missed.
  - If a capability defect is found that cannot be fixed within the current change, record it in `issues/` per `issues/AGENTS.md`; do not leave placeholder markers in code or specifications.
- **Logging** Spot-check the log output of the new integration tests to confirm that `info` and above carry no keys, no prompts, no document content and no full paths outside the workspace.
- **i18n** Verify that every new `app.*` stable code and `StageCode` in `app` is registered in the [app module specification events and errors](../../architecture/modules/app.md#events-and-errors), and confirm there is no hard-coded UI copy.
- **Tests** Run all of `app`'s unit and integration tests (default features and `--features test-support`).
- **Completion criteria** All commands under **UI support overall acceptance** below exit with code 0.

### UI support overall acceptance

```sh
cargo fmt --check
cargo build -p app --locked
cargo build -p app --features test-support --locked
cargo clippy -p app --all-targets --all-features --locked -- --deny warnings
cargo test -p app --locked
cargo test -p app --features test-support --locked
cargo test -p workspace --lib --locked settings::tests
cargo metadata --locked --no-deps --format-version 1
git diff --check
```

Every command exits with 0. The direct workspace dependencies of `app` are still limited to business crates (`logging`, `types`, `canvas`, `workspace`, `agent`, `providers`, `connectors`), excluding `gpui`, `ui` and `library/*`, and the default features pull in no `tempfile`. Once this section's acceptance passes, the `ui` implementation can be delivered.

## 10. Media and scene assembly

`ui` operates authorized media, offscreen scenes and previz only through `AppHandle`. "Player and media tool assembly", "Offscreen scene preview and framing" and "Previz sessions and canvas assembly" in the [app module specification](../../architecture/modules/app.md) define the security, task and submission boundaries; type signatures are in "Public API" of the same specification.

| Order | Task | Prerequisite |
|---|---|---|
| 1 | U13 media and scene assembly scaffolding | U12 |
| 2 | U14 player and media tool assembly | U13, [media work order](media.md) M1–M3 |
| 2 | U15 offscreen scene preview and framing | U13, [scene work order](scene.md) S3 |
| 3 | U16 previz sessions and canvas assembly | U13, U14's media engine configuration, [media M4](media.md#m4-preview-video-encoding), [previz work order](previz.md) T1–T4 |

U14 and U15 modify their own files and can be merged independently. U16 does not need to wait for U15. U13 owns the manifest, the lock file and shared lifecycle wiring, and syncs the root `Cargo.lock` serially per the [interlocking order](README.md#ui). This section adds only media and scene business dependencies; code carries no comments, and new dependencies not listed, production `unwrap`, `panic!` and `unsafe` are forbidden, as is bypassing `workspace` for persistence. Before the UI consumes real capabilities, cancellation and degradation can be verified through this section's test assembly.

### U13 Media and scene assembly scaffolding

- **Purpose** Fix the file ownership of the existing modules and the new AppHandle methods; centrally handle the release of background resources when a project, canvas or the application closes.
- **Prerequisites** U12 passed. Read `crates/app/src/{runtime,startup,project,canvas_slot}.rs` and `crates/workspace/src/{private_temporary,files}.rs`.
- **Files**
  - Modify: `crates/app/Cargo.toml`, `Cargo.lock`, declaring the workspace dependencies on `media`, `scene` and `previz`, plus the `local-models` workspace dependency needed for file transcription assembly. `previz` uses the library target that does not pull in the Bevy editor.
  - Modify: `crates/app/src/{app,contracts}.rs`, declaring the assembly files in `app.rs` and the previz session identifier, state and `AppEvent::PrevizStudioChanged` in `contracts.rs`. The other public types are provided by the individual assembly modules.
  - Modify: `crates/app/src/{runtime,startup,project,canvas_slot}.rs`, adding lazy state for the three assemblies and unified shutdown wiring; do not create a GPU, open an audio device or start an editor at startup.
  - Create: `crates/app/src/{media_view,scene_view,previz_studio}.rs` and `crates/app/src/media_scene_files.rs`. The first three files are filled by their corresponding tasks, and the last is edited only by U13, reusing authorized file snapshots, staging and batch publication, with its private interface verified inside that file.
- **Interfaces** U13 declares the previz session identifier, state and event; U14–U16 are responsible for the actual functionality and the public types of each assembly module. U13's shared functions are exposed only within the crate. A publication target records the original project, canvas, node and source file revision; a preview snapshot does not need a canvas output target.
- **Steps**
  1. Declare the three assemblies as `pub` submodules, invoked through the existing AppHandle entry points. When the scaffolding is merged the three modules need not export business types; each implementer declares and re-exports the public types listed in the specification in its own file, keeping `AppHandle` at the crate root. The submodules initially declare only the existing `pub(crate)` lifecycle entry points and minimal lazy state, do not reference module types still being implemented, and do not predefine empty shell public frame types.
  2. In `media_scene_files.rs`, read authorized snapshots with directory entry keys and revisions through `workspace`. Allocate source and output directories with `PrivateTemporaryRoot::create_directory`; at most one input snapshot is being copied at a time, and the read buffer is released once writing completes. Check size and concurrency budget before allocating output. Grouped publication reuses U7's media node data mapping and drives the same original canvas session queue; after writing media through an exclusive path, submit the nodes as one `CanvasCommand::Batch`. Check ownership and source revisions before publishing, and re-check the target identity within the same session queue. Failure reclaims only the exclusive temporary files and artifacts of this task that are not yet referenced.
  3. Notify the affected assembly state before a canvas closes or reloads, a project switches, or the application shuts down, and release sessions per module. Any session that might hold disk writes must wait for completion, cancel, or report a save failure before the lease is released. After cancellation, leave a verifiable terminal state in the lease and state tables.
- **Caveats and pitfalls** Leaving the startup scope does not mean background IO has finished. Do not shut down tasks of another module that is not yet assembled as part of a global synchronous close. `file_ops`, the session serial queue and the global state lock follow the ordering of §9.
- **Logging** Debug log the state and counts of authorization, staging and cleanup; cleanup failures log the error code and stage. Absolute paths, media content and scene content are forbidden.
- **i18n** No new copy. Returns `workspace.*`, `app.stale_edit`, `app.cancelled`.
- **Tests** Original file link replacement, unauthorized paths, private staging, late results after close and cleanup after a failed batch creation are all verified in temporary directories; the close scopes of project sources and global asset sources do not interfere with each other.
- **Completion criteria** `cargo build -p app --locked`, `cargo test -p app --lib --locked media_scene_files` and `git diff --check` exit with code 0.

### U14 Player and media tool assembly

- **Purpose** Wire C6 and media nodes to real playback, probing, waveform, processing, analysis and export; all files are authorized within the original workspace, and long tasks go through the existing task center.
- **Prerequisites** U13, [media](media.md) M1–M3; reuse U7's asset/canvas mapping, U8's quoting and generation, and U9's test harness. Read the grouped results in `master:packages/nodes/frameAnalysisNode/src/resultNodes.ts` and the clip retake, subtitle and export tools in `master:packages/nodes/videoNode/src/index.vue`. Check [player and media tool assembly](../../architecture/modules/app.md#player-and-media-tool-assembly).
- **Files**
  - Modify: `crates/app/src/media_view.rs`, implementing this task's methods, the player lease, domain type re-exports and the test double assembly under `test-support` only.
  - Create: `crates/app/tests/media_view.rs`, going through the same AppHandle for real authorization and submission.
- **Interfaces** `open_media_player`, `media_probe`, `media_waveform`, `start_media_operation` and the corresponding app contracts. Test doubles are injected into this instance by `TestAppHarness::install_media_view_fake(&self, fake: Arc<MediaViewFake>)`; `MediaViewFake::new()` creates an independent fake device, `push_playback(&self, snapshot: PlayerSnapshot)` and `push_operation(&self, output: Result<MediaOperationOutput, AppError>)` provide scripted samples, and `take_calls(&self) -> Vec<MediaViewCall>` verifies actual control, cancellation and release.
- **Steps**
  1. Resolve the input and call U13's staging path or verified bytes; `MediaInput::NodeOutput` uses the bound output ID and the same version of node data, and raw URLs from the UI are forbidden. Validate player arguments, states and the FFmpeg compatibility path per the [media playback contract](../../architecture/modules/media.md#playback). The handle holds the staging; on close, cancel the subscription and player control before releasing the staging.
  2. Reuse U13's current session check and forward probing, waveform and typed operations. Media tool result file names accept only a single relative segment, and `workspace` verifies the regular file and format; sources must be authorized by U13, and subtitles are a multi-source operation. Map long operations to progress, cancellation and terminal states with the assigned `TaskId`, and batch-publish the already authorized output onto the original canvas of `with_canvas_target`.
  3. Frame analysis generates the report and required artifacts from the output types selected at the start, then publishes per the old grouping of every 12 scenes. AI assistance uses the already selected text provider, and on failure keeps the local report and error state. Limit errors, source invalidation and user cancellation trigger no model call.
  4. Transcription calls the already assembled local model, keeps the language argument and the original node, and creates a text node on the target canvas. Environments without a model verify a recoverable unavailable response; environments with an installation must accept real file transcription. Retake reuses `GenerationRequest::with_target`, quoting, cost confirmation and the result-unknown chain; bind the user-confirmed source and output, and never replay the submission.
  5. Let `app` hold the configured `MediaEngine` so that U16 can reuse FFmpeg discovery and mode settings; the preview video encoding wiring belongs to U16.
- **Caveats and pitfalls** A player losing focus does not need to end a media tool task the user started independently; no result may be submitted after the project or canvas becomes invalid. When system FFmpeg is already available, the capability must not depend on the settings interface of UI-24.
- **Logging** Track with `task_id`, operation kind, frame/artifact counts, stable codes and stages; never log source file paths, subtitles, text prompts or model keys.
- **i18n** Stable codes and stages are defined by [media](../../architecture/modules/media.md#events-and-errors), [local models](../../architecture/modules/local-models.md#events-and-errors) and the existing generation states; new app contexts use `app.stale_edit`, `app.cancelled` or `app.capability_unavailable`.
- **Tests** Cover playback states, slow consumers and late frames, releasing staging files after snapshotting, cancellation after a compatible preview, subtitle path escapes, refusal to export after a source revision change, a single submission against the original node, FFmpeg missing and available, transcription not ready, and retake submitting nothing without approval.
- **Completion criteria** `cargo test -p app --features test-support --test media_view --locked` and `cargo build -p app --locked` exit with code 0; real module entry points additionally run controlled FFmpeg and audio device samples per the media work order.

### U15 Offscreen scene preview and framing

- **Purpose** Bridge `scene`'s CPU RGBA previews and write actual framing results into the original canvas, without depending on the previz window.
- **Prerequisites** U13, [scene](scene.md) S3; read the framing layout in `master:packages/nodes/imageNode/src/usePanoramaCapture.ts` and the [app slot conventions](../../architecture/modules/app.md#runtime-and-canvas-slots).
- **Files**
  - Modify: `crates/app/src/scene_view.rs`, implementing lazy assembly of the offscreen device, scoped requests, framing publication and test doubles.
  - Create: `crates/app/tests/scene_view.rs`, verifying GPU availability and the real submission boundary.
- **Interfaces** `render_scene_preview`, `start_scene_capture` and the corresponding app contracts. Test doubles are injected by `TestAppHarness::install_scene_view_fake(&self, fake: Arc<SceneViewFake>)`; `SceneViewFake::new()`, `push_preview(&self, result: Result<PreviewFrame, AppError>)`, `push_capture(&self, result: Result<Vec<Vec<u8>>, AppError>)`, `take_calls(&self) -> Vec<SceneViewCall>`.
- **Steps**
  1. Create a `scene::SceneContext` once in the lazy scene state of `Shared`. Resolve the original canvas, node and input on Tokio; the panorama image is read from that node through an allowlisted image path, then passed to `PanoramaRenderer::set_image`. Bound file reads with the app staging boundary and bound decoded sizes per the scene module. Lighting and multi-angle use the scene module's normalized arguments.
  2. Return the `PreviewFrame` produced by the real renderer directly to the request still in the original canvas. Early cancellation and concurrency budget rejection produce only stable errors and the corresponding events; stale renders never enter the next project.
  3. Have the framing task call `scene`'s `capture`, respecting the layout, view order and number of returned PNGs. Re-validate the frame output, original path and revision, reuse U13's batch publication, place the images near the original node and avoid existing nodes downward. Return the created node IDs.
- **Caveats and pitfalls** Pixel data does not go into global events, avoiding filling the broadcast. A project switch must not wait for GPU readback to finish before releasing the caller; device-side resource recovery is managed by scene.
- **Logging** Use the request size, duration, background result and stable code; never log file names, image content or scene content.
- **i18n** From [scene](../../architecture/modules/scene.md#events-and-errors) and `app.stale_edit`, localized by the UI.
- **Tests** Use fake frames to verify valid results, a full queue, cancellation and late results after a project switch; verify that real U13 publication does not write to the wrong canvas, and that after a PNG output failure only this task's files are cleaned up.
- **Completion criteria** `cargo test -p app --features test-support --test scene_view --locked` and `cargo build -p app --locked` exit with code 0.

### U16 Previz sessions and canvas assembly

- **Purpose** Deliver the home page entry, scene tracking, saving, generation, closing and export around the companion Bevy editor.
- **Prerequisites** U13, U14's media engine configuration, [media M4](media.md#m4-preview-video-encoding), [previz](previz.md) T1–T4; read `createScene`, `renameScene` and `generate` in the legacy home page and `sceneFilePath`, `writeSceneText` and `exportCanvas` in the legacy scene node on `master`.
- **Files**
  - Modify: `crates/app/src/previz_studio.rs`, implementing restricted companion process configuration, session registration, the save/Agent/media encoding ports, adaptation to the existing list and test doubles.
  - Create: `crates/app/tests/previz_studio.rs`, accepted with a scripted companion process and temporary directories.
- **Interfaces** `previz_scenes`, `previz_cover`, `create_previz_scene`, `rename_previz_scene`, `forget_previz_scene`, `open_previz_studio`, `close_previz_studio`, `previz_studio_state`, `start_previz_export` and the corresponding app contracts. The test assembly `TestAppHarness::install_previz_studio_fake(&self, fake: Arc<PrevizStudioFake>)` provides a controlled companion process; `PrevizStudioFake::new()`, `push_event(&self, event: PrevizStudioFakeEvent)`, `take_calls(&self) -> Vec<PrevizStudioCall>`.
- **Steps**
  1. Reuse `ProjectRegistry::scenes`, `register_scene`, `rename_scene` and `forget_scene` to manage registration. When creating, acquire the edit lease of the authorized empty directory, write the legacy name `白模预演.json` (previz.json) and register it; when opening an existing one, validate the directory and file without fabricating a new scene. Renaming and removal do not modify the source directory. Read the fixed 320×180 PNG cover through existing authorization; when the cover is missing return `None`.
  2. Use the fixed path of the pre-validated installation root and call `previz::Studio::run`. Bind the scope to the editing session and provide `SceneStorage`, `AssistantPort` and `VideoExporter`. Input files, Agent messages and temporary media are all authorized by app first; pipe messages cannot select a workspace path or program.
  3. Adopt the `master` scene path, copy snapshots and recovery fields. Write assets and the scene by revision first, then write references through the original canvas session; re-validate the target revision when handling exit and retry. If closing requires saving, wait for the same session's save result; an explicit cancel of the exit releases no still-active editing state.
  4. Wire in validation of the generated copy, aspect, duration and attachments using the real Agent ports; when there is no provider or it fails, keep the created scene so editing can continue. Reuse U14's media engine configuration, adapt `previz::VideoExporter` to M4's `MediaEngine::encode_rgba_video`, and forward shared frames in order. End encoder input only when the producer explicitly succeeds, and after verification save to the one-time `SaveTarget` or bind to the original canvas, filtering out nonexistent node types at open time. When exporting to a canvas, never infer the target from the current focus or the currently active canvas.
  5. Publish `PrevizStudioChanged` after committing the session state, and expose a synchronous read by ID. Companion-initiated close, cancelled close and a crash all enter the corresponding terminal state or return `Ready`. Missing components, an unavailable GPU or a crash degrade with stable capability codes. App closes stdin and the process handle and waits within bounds; work and staging are reclaimed before the associated project exits.
- **Caveats and pitfalls** Close/crash is different from delete; neither saving nor exporting may modify old references or write across projects. Ensure that the companion process lifecycle overlaps the workspace's original lease, rejecting "replay previously written content after a restart".
- **Logging** Log session IDs, task IDs, lifecycle stages, result counts and error codes; never log dialogue, scripts, prompts, reference image content or absolute paths.
- **i18n** Mapped from [previz stable error codes](../../architecture/modules/previz.md#events-and-errors) and the existing app/Agent codes.
- **Tests** Cover empty/non-empty/invalid directories, opening old scenes and references, removal of a registration keeping files, re-opening reusing a session, cancelled close keeping edits, rejection of late cross-project events, save faults, crash recovery of the process, committing state before emitting the event, reading the session terminal state after subscription recovery, file export, preview encoding progress and cancellation, and batch publication to the original canvas.
- **Completion criteria** `cargo test -p app --features test-support --test previz_studio --locked` and `cargo build -p app --locked` exit with code 0; check windows and reclamation against the real three-platform records of [Previz T1](previz.md).

### Media and scene assembly acceptance

```sh
cargo build -p app --locked
cargo clippy -p app --all-targets --all-features --locked -- --deny warnings
cargo test -p app --locked
cargo test -p app --features test-support --locked
cargo metadata --locked --no-deps --format-version 1
cargo fmt --check
git diff --check
```

Commands return 0. Default and test features stay independent, and `app` pulls in only the listed business dependencies. An installation without the previz companion can still play media and show offscreen scenes; an environment without a GPU can continue to play or process media. Real-environment acceptance is described in the work order of each corresponding module.
