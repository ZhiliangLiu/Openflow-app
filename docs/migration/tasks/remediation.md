# Design revision work order

## 1. Overview

This work order splits the code changes of the design revision to already delivered modules (logging, types, workspace, canvas, providers, agent, connectors, app) into independently executable tasks. Each task applies one section of a module specification and closes one or more gaps in `issues/`. Each module's original work order ([logging](logging.md), [types](types.md), [workspace](workspace.md), [canvas](canvas.md), [providers](providers.md), [agent](agent.md), [connectors](connectors.md), [app](app.md)) still describes the first-delivery build steps; where the two conflict, the module specification and this work order take precedence.

This work order records the implementation steps delivered before the semantic cutover. Task 5A in the [project-model implementation plan](../../architecture/modules/project-model.md#implementation-plan) removes legacy project loading and the legacy project checkpoint path from the normal project boundary; legacy projects and canvases are refused before any write, and the built-in AI migration guide moves content into a new project. Independent provider, template and global settings formats keep their own compatibility rules. Current compatibility rules are in [MIGRATION_PLAN §4](../MIGRATION_PLAN.md#4-data-compatibility-and-performance-acceptance).

Design sources: [logging](../../architecture/modules/logging.md), [types](../../architecture/modules/types.md), [workspace](../../architecture/modules/workspace.md), [canvas](../../architecture/modules/canvas.md), [providers](../../architecture/modules/providers.md), [agent](../../architecture/modules/agent.md), [connectors](../../architecture/modules/connectors.md), [app](../../architecture/modules/app.md). For the gap list see [issues/README.md](../../../issues/README.md); this file does not repeat gap descriptions.

## 2. Implementer rules

- Work in a separate worktree (based on `rust`) and modify only the paths listed in a task's "Files" section.
- Write no comments in code, example signatures or tests; production code does not use `unwrap`, `expect`, `panic!`, `todo!`, `unreachable!` or `unsafe`.
- Add no dependencies. Any dependency that needs adding is named in the corresponding task (CN-4's `async-trait`, CN-10's dev-dependencies); add nothing else, and stop and explain when a new dependency is genuinely required.
- Use only `logging::{error,warn,info,debug,trace}!` for logging, with messages written as registered event names; never log secrets or user content. Business crates do not produce UI strings; errors use stable codes, and `ui` handles localization.
- When a fix is complete, move the corresponding issue file into `archive/issues/` in the same change, remove the corresponding row from `issues/README.md`, and confirm the module specification matches the code (see [issues/AGENTS.md](../../../issues/AGENTS.md#fix-rules)). Add no new issues, TODOs or `shortcut:` comments.
- Verify with the commands listed in this file; fix failures instead of loosening checks.

## 3. Dependency graph and parallel order

Waves: 1 contracts and scaffolding, 2 in-module fixes, 3 app assembly, 4 verification and closure. Within a wave, tasks listed in the prerequisites column must finish first; tasks without a prerequisite relationship and with disjoint files can run in parallel. Shared files (`Cargo.toml`, `Cargo.lock`, crate root modules) are edited only by scaffolding tasks.

| Wave | Content | Tasks |
|---|---|---|
| 1 | Contracts and scaffolding | TYP-1, TYP-2, LOG-1, WS-1, CV-1, PRV-1, AG-1, AG-2, CN-1, CN-2, CN-3, APP-1 |
| 2 | In-module fixes | LOG-2, LOG-3, LOG-4, LOG-5, WS-2, WS-3, WS-4, WS-5, WS-6, WS-7, WS-8, CV-2, CV-3, CV-4, CV-5, CV-6, PRV-2, PRV-3, PRV-4, PRV-5, AG-3, AG-4, AG-5, AG-6, AG-7, AG-8, AG-9, CN-4, CN-5, CN-6, CN-7, APP-2, APP-3 |
| 3 | app assembly | APP-4, APP-5, APP-6, APP-7, APP-8, APP-9, APP-11 |
| 4 | Verification and closure | LOG-6, LOG-7, LOG-8, LOG-9, WS-9, WS-10, WS-11, CV-7, CV-8, CV-9, PRV-6, PRV-7, PRV-8, PRV-9, CN-8, CN-9, CN-10, APP-10 |

| Task | Module | Wave | Prerequisites | Crate files touched |
|---|---|---|---|---|
| TYP-1 | types | 1 | None | `crates/types/src/task.rs` |
| TYP-2 | types | 1 | None | `crates/types/src/error.rs`, `crates/types/tests/types.rs` |
| LOG-1 | logging | 1 | None | `crates/logging/src/contracts.rs`, `crates/logging/src/handle.rs`, `crates/logging/src/diagnostics.rs` (compile adaptation only), `crates/logging/src/database.rs` (compile adaptation only), `crates/logging/tests/logging.rs` (compile adaptation only) |
| LOG-2 | logging | 2 | LOG-1 | `crates/logging/src/redact.rs`, `crates/logging/src/layer.rs` |
| LOG-3 | logging | 2 | LOG-1, LOG-2, LOG-4, LOG-5 | `crates/logging/src/handle.rs`, `crates/logging/tests/logging.rs` |
| LOG-4 | logging | 2 | LOG-1 | `crates/logging/src/database.rs`, `crates/logging/src/writer.rs` |
| LOG-5 | logging | 2 | LOG-1, LOG-4 | `crates/logging/src/diagnostics.rs` |
| LOG-6 | logging | 4 | LOG-3, LOG-5 | `crates/logging/src/diagnostics.rs` (`#[cfg(test)]` modules only) |
| LOG-7 | logging | 4 | LOG-2, LOG-3, LOG-4 | `crates/logging/tests/load.rs` (created), `crates/logging/src/database.rs` (`#[cfg(test)]` module only) |
| LOG-8 | logging | 4 | LOG-3 | `crates/logging/tests/platform.rs` (created), `crates/logging/tests/power_loss.rs` (created) |
| LOG-9 | logging | 4 | LOG-3, WS-8, CV-6, PRV-5, AG-9, CN-7, APP-9 | Files under each crate's `src/*.rs` containing `logging::{trace,debug,info,warn,error}!`, each crate's root module file, `crates/<crate>/tests/log_events.rs` (created), `crates/app/src/startup.rs` |
| WS-1 | workspace | 1 | None | `crates/workspace/Cargo.toml`, `src/workspace.rs`, `src/contracts.rs`, `src/error.rs`, create `src/private_temporary.rs`, `src/directories.rs`, `src/export.rs`, `src/settings_watch.rs`; modify placeholder signatures in `src/files.rs`, `src/operations.rs`, `src/archive.rs`, `src/settings.rs` |
| WS-2 | workspace | 2 | WS-1 | `src/files.rs`, `src/operations.rs`, `src/watch.rs`, `tests/files.rs`, `tests/operations.rs`, `tests/watch.rs`, `tests/archive.rs` |
| WS-3 | workspace | 2 | WS-2 | `src/access.rs`, `src/files.rs`, `tests/operations.rs` |
| WS-4 | workspace | 2 | WS-2, WS-3, WS-6 | `src/directories.rs`, `src/private_temporary.rs`, `src/operations.rs`, create `tests/directories.rs`, `tests/private_temporary.rs` |
| WS-5 | workspace | 2 | WS-4 | `src/archive.rs`, `tests/archive.rs` |
| WS-6 | workspace | 2 | WS-3 | `src/platform.rs`, `src/files.rs`, `tests/paths.rs`, `tests/files.rs` |
| WS-7 | workspace | 2 | WS-1 | `src/settings.rs`, `src/settings_watch.rs`, `tests/settings.rs` |
| WS-8 | workspace | 2 | WS-2, WS-4 | `src/export.rs`, create `tests/export.rs` |
| WS-9 | workspace | 4 | WS-1 to WS-8 | Create `.github/workflows/workspace-platform.yml`; modify platform branches in `crates/workspace/src/*.rs` and `tests/*.rs` when necessary |
| WS-10 | workspace | 4 | WS-7, WS-5 | New files in `crates/workspace/tests/fixtures/`, `tests/settings.rs`, `tests/archive.rs` |
| WS-11 | workspace | 4 | WS-4 | Create `crates/workspace/tests/performance.rs` |
| CV-1 | canvas | 1 | None | `crates/canvas/src/session.rs`, `src/error.rs`, `src/contracts.rs`, `tests/session.rs`, `crates/app/src/save.rs` |
| CV-2 | canvas | 2 | None | `crates/canvas/Cargo.toml`, `Cargo.lock`, create `crates/canvas/tests/number_forms.rs`, `tests/fixtures/number-forms.json` |
| CV-3 | canvas | 2 | CV-1 | `crates/canvas/src/session.rs`, `tests/session.rs`, `tests/structure.rs` |
| CV-4 | canvas | 2 | CV-1 | `crates/canvas/src/clipboard.rs`, `tests/clipboard.rs`, the places in `crates/app/src/` that call `ClipboardPayload::copy` and `has_workspace_references` |
| CV-5 | canvas | 2 | CV-1, CV-3 | `crates/canvas/src/session.rs`, `src/contracts.rs`, `tests/session.rs` |
| CV-6 | canvas | 2 | CV-4, CV-5 | `crates/canvas/src/document.rs`, `src/session.rs`, `src/query.rs`, `src/structure.rs`, `src/clipboard.rs`, `tests/document.rs`, `tests/session.rs` |
| CV-7 | canvas | 4 | CV-3 | `crates/canvas/tests/layout.rs`, `tests/fixtures/layout-multirow.json`, `crates/canvas/src/layout.rs` (only if tests expose defects) |
| CV-8 | canvas | 4 | CV-2 | New files in `crates/canvas/tests/fixtures/`, `tests/document.rs`, `tests/query.rs` |
| CV-9 | canvas | 4 | CV-6 | Create `crates/canvas/tests/performance.rs` |
| PRV-1 | providers | 1 | None | `crates/providers/src/contracts.rs`, `crates/providers/src/providers.rs`, `crates/providers/src/readonly.rs` (new); signature-only mechanical changes to `media.rs`, `template.rs`, `builtin.rs`, `text.rs` and existing `tests/*.rs` needed to compile |
| PRV-2 | providers | 2 | PRV-1 | `crates/providers/src/media.rs`, `crates/providers/tests/media_recovery.rs`, `crates/providers/tests/media_download.rs` (new) |
| PRV-3 | providers | 2 | PRV-1 | `crates/providers/src/text.rs`, `crates/providers/tests/text_protocols.rs`, `crates/providers/tests/text_files.rs` (new) |
| PRV-4 | providers | 2 | PRV-1 | `crates/providers/src/template.rs`, `crates/providers/tests/template_adapter.rs` (new) |
| PRV-5 | providers | 2 | PRV-1 | `crates/providers/src/builtin.rs`, `crates/providers/tests/builtin_adapter.rs` (new) |
| PRV-6 | providers | 4 | PRV-2 | `crates/providers/tests/legacy_checkpoint.rs` (new), `crates/providers/tests/fixtures/legacy/` (new) |
| PRV-7 | providers | 4 | PRV-2, PRV-3 | `crates/providers/tests/platform_network.rs` (new) |
| PRV-8 | providers | 4 | PRV-3 | `crates/providers/tests/real_replay.rs` (new), `crates/providers/tests/fixtures/real/` (new) |
| PRV-9 | providers | 4 | PRV-1, PRV-2 | `crates/providers/tests/plugin_port.rs` (new) |
| AG-1 | agent | 1 | None | `crates/agent/src/contracts.rs`, `crates/agent/src/agent.rs`; signature-only mechanical changes to `runtime.rs`, `automation.rs` and existing `tests/*.rs` needed to compile |
| AG-2 | agent | 1 | AG-1 | `crates/agent/src/runtime.rs` (split), `crates/agent/src/agent.rs`, new `turn.rs`, `context.rs`, `builtin_tools.rs`, `session_list.rs`, `attachments.rs`, `mentions.rs`, `team.rs`, `temporary.rs`, `automation_tool.rs` |
| AG-3 | agent | 2 | AG-1, AG-2 | `crates/agent/src/automation.rs`, `crates/agent/src/schedule.rs`, `crates/agent/src/automation_tool.rs`, `crates/agent/tests/automation.rs` |
| AG-4 | agent | 2 | AG-1, AG-2 | `crates/agent/src/session.rs`, `crates/agent/src/session_list.rs`, `crates/agent/tests/session_files.rs` (new) |
| AG-5 | agent | 2 | AG-2 | `crates/agent/src/turn.rs`, `crates/agent/tests/retry.rs` (new) |
| AG-6 | agent | 2 | AG-1, AG-2, PRV-1 | `crates/agent/src/context.rs`, `crates/agent/src/attachments.rs`, `crates/agent/src/mentions.rs`, `crates/agent/tests/context.rs` (new) |
| AG-7 | agent | 2 | AG-1, AG-2 | `crates/agent/src/runtime.rs`, `crates/agent/src/modes.rs`, `crates/agent/tests/lifecycle.rs` (new) |
| AG-8 | agent | 2 | AG-1, AG-2 | `crates/agent/src/builtin_tools.rs`, `crates/agent/src/team.rs`, `crates/agent/tests/team.rs` (new), `crates/agent/tests/fixtures/storyboard-team/` (new) |
| AG-9 | agent | 2 | AG-1, AG-2 | `crates/agent/src/temporary.rs`, `crates/agent/tests/temporary.rs` (new) |
| CN-1 | connectors | 1 | None | `crates/connectors/src/browser.rs`, `crates/connectors/tests/browser.rs` |
| CN-2 | connectors | 1 | None | `crates/connectors/src/mcp.rs`, `crates/connectors/tests/mcp.rs`, `crates/connectors/tests/fixtures/mcp/` |
| CN-3 | connectors | 1 | None | `crates/connectors/src/mcp_bundle.rs`, `crates/connectors/tests/mcp_bundle.rs`, `crates/connectors/tests/fixtures/mcp_bundle/` |
| CN-4 | connectors | 2 | CN-3 | `crates/connectors/src/a2a.rs`, `crates/connectors/tests/a2a.rs`, `crates/connectors/Cargo.toml`, root `Cargo.lock` |
| CN-5 | connectors | 2 | CN-2 | `crates/connectors/src/web.rs`, `crates/connectors/tests/web.rs` |
| CN-6 | connectors | 2 | CN-2 | `crates/connectors/src/mcp.rs`, `crates/connectors/tests/mcp.rs` |
| CN-7 | connectors | 2 | CN-1 | `crates/connectors/src/browser.rs`, `crates/connectors/tests/browser.rs` |
| CN-8 | connectors | 4 | CN-2, CN-7 | `crates/connectors/tests/mcp.rs`, `crates/connectors/tests/browser.rs` |
| CN-9 | connectors | 4 | CN-4, CN-5 | `crates/connectors/tests/{mcp,a2a,web}_replay.rs`, `crates/connectors/tests/fixtures/live/` |
| CN-10 | connectors | 4 | CN-5 | `crates/connectors/tests/web_tls.rs`, `crates/connectors/tests/fixtures/tls/`, `crates/connectors/Cargo.toml`, root `Cargo.lock` |
| APP-1 | app | 1 | None | `crates/app/src/{app,contracts,adapters}.rs`, `crates/app/src/adapters/*.rs` (stubs), `crates/app/src/{startup,directories,watcher,project_checks,operations,project_library,platform_entry,runtime,canvas_slot}.rs` (stubs), `crates/app/Cargo.toml`, root `Cargo.lock` |
| APP-2 | app | 2 | APP-1, CV-1, CV-6 | `crates/app/src/{runtime,canvas_slot,project,save}.rs`, `crates/app/tests/runtime_bridge.rs` |
| APP-3 | app | 2 | APP-1 | `crates/app/src/{startup,directories}.rs`, `crates/app/tests/{startup,directories}.rs` |
| APP-4 | app | 3 | APP-2 | `crates/app/src/{watcher,project_checks}.rs`, `crates/app/tests/project_scope.rs` |
| APP-5 | app | 3 | APP-2 | `crates/app/src/{project_library,project_checks,operations}.rs`, `crates/app/tests/project_lifecycle.rs` |
| APP-6 | app | 3 | APP-2, CN-5 | `crates/app/src/platform_entry.rs`, `crates/app/src/adapters/{dialogs,file_manager,url_opener,project_export,project_clone,chat_image}.rs`, `crates/app/tests/route_entrypoints.rs` |
| APP-7 | app | 3 | APP-2, CN-2, CN-3 | `crates/app/src/adapters/{connector_settings,connector_approvals}.rs`, `crates/app/tests/connectors_integration.rs` |
| APP-8 | app | 3 | APP-7, CN-5, CN-6, CN-7 | `crates/app/src/adapters/{connector_tools,remote_team,browser_view,plugin_http}.rs`, `crates/app/tests/connectors_tools.rs` |
| APP-9 | app | 3 | APP-7, CN-2 | `crates/app/src/adapters/legacy_import.rs`, `crates/app/tests/legacy_import.rs`, `crates/app/tests/fixtures/legacy-connectors.json` |
| APP-10 | app | 4 | APP-3, APP-5 | `crates/app/tests/lock_contention.rs` |
| APP-11 | app | 3 | APP-1, APP-2, AG-9, PRV-2, PRV-3 | `crates/app/src/adapters/{model_resolver,tool_provider,remote_team,session_store,attachment_store,team_catalog,file_cache,temporary_session,legacy_providers,media_checkpoint}.rs`, `crates/app/tests/agent_providers_ports.rs` |

Cross-module ordering:

- The contract tasks of `workspace` (from WS-1), `canvas` (CV-1, CV-6) and `agent`/`providers` precede `app`'s APP-2 and later assembly tasks.
- CN-5 of `connectors` provides `WebClient::download`/`request` and precedes APP-6 and APP-8.
- LOG-9 rewrites logging call sites uniformly after in-module fixes and app assembly in each crate, avoiding contention over the same files with other tasks.
- The root `Cargo.lock` is updated by APP-1, CV-2, CN-4 and CN-10, merged serially in that order, with the later side syncing the earlier side's lock file first.

## 4. Final file tree

New or split source files (the rest are modifications to existing files):

~~~
crates/types/       task.rs, error.rs (modified)
crates/logging/     contracts.rs, handle.rs, redact.rs, layer.rs, database.rs, diagnostics.rs (modified); tests/load.rs, platform.rs, power_loss.rs (created)
crates/workspace/   private_temporary.rs, directories.rs, export.rs, settings_watch.rs (created); files.rs, operations.rs, archive.rs, settings.rs, access.rs, platform.rs (modified)
crates/canvas/      session.rs, clipboard.rs, document.rs, query.rs, structure.rs (modified); tests/number_forms.rs, performance.rs (created)
crates/providers/   readonly.rs (created); contracts.rs, media.rs, text.rs, template.rs, builtin.rs (modified)
crates/agent/       turn.rs, context.rs, builtin_tools.rs, session_list.rs, attachments.rs, mentions.rs, team.rs, temporary.rs, automation_tool.rs (created by splitting runtime.rs); contracts.rs, automation.rs, session.rs (modified)
crates/connectors/  browser.rs, mcp.rs, mcp_bundle.rs, a2a.rs, web.rs (modified)
crates/app/         runtime.rs, canvas_slot.rs, startup.rs, directories.rs, watcher.rs, project_checks.rs, operations.rs, project_library.rs, platform_entry.rs, adapters/*.rs (created); app.rs, project.rs, save.rs (modified)
.github/workflows/  workspace-platform.yml (created)
~~~

## 5. Data flow

~~~
Contract tasks (wave 1)   public types and ports of types / workspace / canvas / providers / agent / connectors
        │
In-module fixes (wave 2)  each crate implements the new semantics in its own files, tested with fakes
        │
app assembly (wave 3)     app implements ModelResolver, ToolProvider, RemoteTeamPort, FileCache, approvals and grants,
        │                 runtime bridging and per-canvas locking, startup degradation and directory resolution
        │
Verification and closure (wave 4)  fixtures, cross-platform, performance, real service replay; LOG-9 unifies the event vocabulary
~~~

## 6. Tasks

A task's "closed issue" is archived only when the corresponding fix is fully complete and passes the completion criteria. Common acceptance commands:

~~~sh
cargo fmt --check
cargo clippy -p <crate> --locked --all-targets -- --deny warnings
cargo test -p <crate> --locked
cargo metadata --locked --no-deps --format-version 1
~~~

Dependency edges between crates must follow the [migration rules](../AGENTS.md#workspace-layout-and-dependency-rules): no direct dependencies between business crates, with the single exception of `agent → providers`.


## types

### TYP-1
**Title**　Add resumable and error to TaskEvent::Interrupted

- **Purpose**　Let `app` distinguish resumable interruptions from those needing user confirmation, and show the reason. Without it the task center cannot express the legacy `interrupted` `resumable` flag and reason.
- **Prerequisites**　None.
- **Files**　Modify `crates/types/src/task.rs` (including the unit tests at the end of the file).
- **Interfaces**　`Interrupted { task_id: TaskId, resumable: bool, error: Option<AppError> }`. `task_id()`, `is_terminal()` (still true), `map_output` (moves both new fields as is).
- **Steps**
  1. Read [module specification › task protocol](../../architecture/modules/types.md#task-protocol) and `status`, `resumable` in `git show master:apps/server/src/utils/media/tasks.ts`.
  2. Change the enum definition and the `Interrupted` matches in the three methods (keep exhaustive matches, add no wildcard).
  3. Update the constructions and matches in the existing tests `task_event_reports_identity_and_terminal_state` and `map_output_changes_only_success`.
  4. Add the new tests.
- **Caveats and pitfalls**　Apart from `types`, no code in the workspace constructs or destructures `Interrupted` (all hits of `grep -rn "Interrupted" crates --include='*.rs'` are agent's own enum); if a new call site is found during implementation, fill it in with the new fields. Do not give the variant default values or wrapping beyond `Option`.
- **Tests**　`interrupted_carries_resumability_and_reason` (`task.rs`): construct `resumable: true, error: None` and `resumable: false, error: Some(AppError::new(ErrorCode::from_static("types.test")))`, assert `task_id()`, `is_terminal()`, and that `resumable` and the error number are unchanged after `map_output`.
- **Logging**　No logging (`types` does not depend on `logging`). **i18n**　None.
- **master source**　`status` (`resumable: false`, 404, 409 text) and `snapshot` in `master:apps/server/src/utils/media/tasks.ts`. Keep: the `resumable` flag and the reason; discard: HTTP status codes and Chinese sentences.
- **Completion criteria**　Common acceptance (`<crate>` = `types`) passes; `cargo test -p types --locked --lib task::tests` reports 8 passed; the dependency graph check (`types`) outputs `0`; `cargo build --workspace --locked` exits 0.
- **Closed issue**　`types-interrupted-resumability`.

### TYP-2
**Title**　Two-way control of ExternalMessage and argument text sanitization, and invisible format characters

- **Purpose**　Prevent external text from reordering, hiding or disguising content in the interface. Without it, external messages could carry characters such as U+202E.
- **Prerequisites**　None.
- **Files**
  - Modify `crates/types/src/error.rs` (including unit tests).
  - Modify `crates/types/tests/types.rs` (add one integration test; snapshot files are unchanged).
- **Interfaces**
  - Private function `fn removable(character: char) -> bool`: `character.is_control()`, or U+2028, U+2029, U+061C, U+200E, U+200F, U+202A to U+202E, U+2066 to U+2069, U+00AD, U+180E, U+200B to U+200D, U+2060 to U+2064, U+206A to U+206F, U+FEFF, U+FFF9 to U+FFFB, U+E0001, U+E0020 to U+E007F.
  - `ExternalMessage::new`: filter out characters where `removable(c) && c != '\n'`, then take the first 1024 `char`s.
  - `insert_param`: for `Text` values, first filter out all `removable` characters, then truncate to 512 `char`s.
- **Steps**
  1. Read [module specification › text sanitization](../../architecture/modules/types.md#text-sanitization).
  2. Add `removable` in `error.rs`, change `ExternalMessage::new` and `insert_param`. Deserialization goes through the same function: verify that `ParamValueVisitor::visit_str` and `visit_string` already reach storage through `insert_param`, keep the truncation logic inside `insert_param`, and do not duplicate it in two places.
  3. Add the unit tests and the integration test.
- **Caveats and pitfalls**
  - Filter before truncating, so removed characters do not count against the limit.
  - Argument text removes even `\n`; `ExternalMessage` keeps `\n`.
  - Add no dependencies; write `removable` with `matches!` over ranges.
- **Tests**
  - `error.rs`: `param_text_strips_controls_and_format_characters`, `external_message_strips_format_and_separator_characters` (for inputs and outputs see the test table of T4 in `docs/migration/tasks/types.md`).
  - `tests/types.rs`: `deserialization_strips_format_characters` (see the T6 test table).
- **Logging**　None. **i18n**　None.
- **master source**　`master:apps/server/src/lib/responseFormat.ts` (`errorFromCause` passed messages to the interface directly); this task is an intentionally added protection with no legacy behavior to preserve.
- **Completion criteria**　Common acceptance (`<crate>` = `types`) passes; `cargo test -p types --locked --lib error::tests` reports 16 passed; `cargo test -p types --locked --test types` reports 7 passed; the dependency graph check (`types`) outputs `0`.
- **Closed issue**　`types-text-format-characters`.

## logging

### LOG-1
**Title**　Contract scaffolding: public signatures for the vocabulary, export, filter source, run evidence and startup failure

- **Purpose**　Fix once the public types and signatures shared by the remaining LOG tasks, so wave 2 tasks only change their own files to compile. Without it, LOG-2, LOG-3, LOG-4 and LOG-5 would all modify `contracts.rs`.
- **Prerequisites**　None.
- **Files**
  - Modify `crates/logging/src/contracts.rs`: add types and methods as below.
  - Modify `crates/logging/src/handle.rs`: add placeholder implementations of `set_gpu_backend` and `record_startup_failure`, and change the `export_diagnostics` signature.
  - Modify `crates/logging/src/diagnostics.rs`: change matches on `ExportRange` variants to read accessors, with unchanged behavior.
  - Modify `crates/logging/src/database.rs`: likewise, only the `ExportRange` match in the `runs` function.
- **Interfaces** (all in `contracts.rs`, exported through `pub use contracts::*`, consistent with [module specification › public interface](../../architecture/modules/logging.md#public-interface))
  - `LogEvents`: a `#[derive(Clone, Copy, Debug)]` struct with private fields `events: &'static [&'static str]`, `numeric_fields: &'static [&'static str]`; `pub const fn new(events: &'static [&'static str]) -> Self`; `pub const fn with_numeric_fields(self, fields: &'static [&'static str]) -> Self`; crate-internal accessors `pub(crate) fn events(&self)`, `pub(crate) fn numeric_fields(&self)`.
  - `LogConfig` new field `pub(crate) events: Vec<LogEvents>` (empty in `new`), and `pub fn with_events(mut self, events: LogEvents) -> Self` appends.
  - `LogError` new variants `InvalidEvents`, `FilterPinned`, `ExportCancelled`, with `#[error]` texts `Invalid log events`, `Log filter fixed by environment`, `Diagnostic export cancelled`, containing no paths.
  - `FilterSource`: `#[derive(Debug, Clone, Copy, PartialEq, Eq)] #[non_exhaustive]`, variants `Configuration`, `Environment`, `EnvironmentRejected`; `LogStatus` new field `pub(crate) filter_source: FilterSource` and accessor `filter_source(&self) -> FilterSource`. Where `writer.rs` constructs `LogStatus`, fill `FilterSource::Configuration` for now.
  - `GpuBackend`: same derives, variants `Metal`, `Vulkan`, `Dx12`; `pub(crate) fn as_str(self) -> &'static str` returning `metal`, `vulkan`, `dx12`.
  - `PreviousRun::panic_observed(&self) -> bool`: `self.run.panic_observed_at.is_some()`.
  - `LogQuery` new fields `project_id: Option<String>`, `pub fn with_project_id(mut self, project_id: impl Into<String>) -> Self`; `Default` is `None`.
  - `ExportRange`: change to `#[derive(Debug, Clone, Default)] #[non_exhaustive] pub struct` with private fields `from: Option<SystemTime>`, `to: Option<SystemTime>`, `run: Option<String>`, `max_records: u64`; `Default`'s `max_records` is `100_000`; `new()`, `with_from`, `with_to`, `with_run`, `with_max_records(self, n: u64)` (clamped to `1..=1_000_000`); crate-internal accessors `from()`, `to()`, `run()`, `max_records()`.
  - `DiagnosticsReport` new field `truncated: bool` and accessor `truncated(&self) -> bool`.
  - `handle.rs`: `pub fn export_diagnostics(&self, range: ExportRange, should_cancel: &dyn Fn() -> bool) -> Result<DiagnosticsReport, LogError>`; `pub fn set_gpu_backend(&self, backend: GpuBackend) -> Result<(), LogError>` placeholder returning `Err(LogError::Worker)`; `pub fn record_startup_failure(directory: &Path, app_version: &str, failure: LogError) -> Result<PathBuf, LogError>` placeholder returning `Err(LogError::Directory)`, and `pub use crate::handle::record_startup_failure` in `contracts.rs`.
- **Steps**
  1. Read the code block and table in [module specification › public interface](../../architecture/modules/logging.md#public-interface).
  2. Add types and methods in `contracts.rs` per "Interfaces".
  3. In `diagnostics.rs` and `database.rs`, change `ExportRange::Since(s)` to: when `from()` has a value, use the original "since s" condition; when `run()` has a value, use the original "run ID" condition; when neither has a value, return an empty result. Keep existing tests passing.
  4. In `handle.rs`, change `export_diagnostics`: ignore `should_cancel`, set the destination to `<log directory>/exports` (create it with `DirBuilder` 0700 if missing, default permissions outside Unix), and keep the rest of the existing export call. Add the `set_gpu_backend` and `record_startup_failure` placeholders.
  5. Update call sites in `crates/logging/tests/logging.rs` that use `ExportRange::Since`, `ExportRange::Run` and `export_diagnostics(range, dir)` to the new signatures (this file only gets compile adaptation in this task; it is extended after LOG-3).
- **Caveats and pitfalls**
  - Write no comments in code and use no `unwrap`, `panic!` or `unsafe`.
  - `#[non_exhaustive]` structs can still be constructed directly inside the crate; outside the crate only builders work.
  - The methods of `LogEvents` must be `const fn`, otherwise downstream code cannot write `pub const LOG_EVENTS`.
  - Do not implement vocabulary admission, filter precedence, gpu writes, range upper bounds, record limits, cancellation or the startup failure file in this task; those belong to LOG-2 to LOG-5. Placeholders must not `panic!`.
  - Breakage surface: `ExportRange` changes from an enum to a struct, and `export_diagnostics` loses its `destination` parameter. The workspace currently has no call sites outside `logging` (`grep -rn "export_diagnostics\|ExportRange" crates --include='*.rs'` only matches `crates/logging`), and `app` has not yet wired up export.
- **Tests**　Add to the `tests` module of `contracts.rs`: `export_range_defaults_and_clamps` (default `max_records == 100_000`, `with_max_records(0)` is 1, `with_max_records(2_000_000)` is 1_000_000); `previous_run_reports_panic_after_clean_exit` (construct a `PreviousRun` where both `ended_at` and `panic_observed_at` have values, `exit() == Clean` and `panic_observed()` is true); `log_events_are_const_constructible` (`const EVENTS: LogEvents = LogEvents::new(&["logging.sample"]).with_numeric_fields(&["models"]);` and read the accessors).
- **Logging**　No new logging. **i18n**　Keys for the new error variants are in the UI localization handoff table of `docs/migration/tasks/logging.md` (`log.error.invalid_events`, `log.error.filter_pinned`, `log.error.export_cancelled`); this task does not change `ui`.
- **master source**　None (new contracts).
- **Completion criteria**　Common acceptance (`<crate>` = `logging`) passes; the dependency graph check outputs `0`; `cargo test -p logging --locked --lib contracts::tests` reports 4 passed (1 original plus 3 new).
- **Closed issue**　Partially advances `logging-event-vocabulary`, `logging-export-contract`, `logging-startup-failure-file`, `logging-filter-precedence`, `logging-run-evidence-api`, `logging-query-project-filter`; these issues close only after all tasks listed for each are complete.

### LOG-2
**Title**　Collection layer admits messages and numeric fields per the event vocabulary, and adds agent_run_id

- **Purpose**　Let event names and numeric fields registered by business crates into the database while keeping "unregistered means dropped". Without it, business logs all still show as `log event`.
- **Prerequisites**　LOG-1's `LogEvents`, `LogConfig::events`.
- **Files**
  - Modify `crates/logging/src/redact.rs`: vocabulary data structure and admission functions.
  - Modify `crates/logging/src/layer.rs`: `StoreLayer` and `FieldVisitor` use the vocabulary.
- **Interfaces**
  - `redact.rs`: `pub(crate) struct Vocabulary` with fields `events: HashSet<String>`, `numeric_fields: HashSet<String>`; `pub(crate) fn Vocabulary::build(events: &[LogEvents]) -> Result<Self, LogError>`: event names must satisfy the `<crate>.<event>` syntax (two segments, each `[a-z][a-z0-9_]*`, total length ≤ 96), and numeric field names must match `[a-z][a-z0-9_]*`, be ≤ 48 bytes and differ from any text field name (`task_id`, `session_id`, `project_id`, `agent_run_id`, `state`, `status`, `error.code`, `error.id`, `error.causes`, `message`, `run_id`), otherwise return `LogError::InvalidEvents`; duplicates are merged. `pub(crate) fn Vocabulary::message<'a>(&self, value: &'a str, module: &str) -> Option<&'a str>`: returns `value` when it is registered and its `<crate>` segment equals `module` (`-` in `module` is treated as `_`). `pub(crate) fn Vocabulary::numeric_field(&self, name: &str) -> bool`: one of the 11 built-in fields or registered.
  - `agent_run_id`: add to `text_field_name` and `safe_text_field` (the value must be a 36-byte hyphenated UUID, reusing the existing `uuid` function). It is not an `identifier_field` and does not write a database column.
  - Delete `safe_message` (9 fixed phrases) and the fixed matching of `safe_number_field`, switching to `Vocabulary`. Keep `safe_span_name` and `safe_module`.
  - `StoreLayer::new` gains the parameter `vocabulary: Arc<Vocabulary>`; `FieldVisitor` holds `&Vocabulary` and the current target module.
- **Steps**
  1. Read [module specification › event vocabulary](../../architecture/modules/logging.md#event-vocabulary).
  2. Add `Vocabulary` and `agent_run_id` in `redact.rs`, adjust `text_field_name` and `safe_text_field`, and update the tests in that file.
  3. In `FieldVisitor::record_str` in `layer.rs`: the `message` field goes through `vocabulary.message(value, module)`, and when it fails `visitor.message` is `None` (the existing fallback is `log event`). `FieldVisitor::number` uses `vocabulary.numeric_field`.
  4. In `on_event`, pass `module` (the result of `safe_module`) to the visitor; `event.is_log()` and the third-party path keep the fixed text `third-party log event`.
  5. Update existing tests in `layer.rs`: change assertions such as `message = "task started"` to registered event names (in tests use `Vocabulary::build(&[LogEvents::new(&["agent.task_started"]).with_numeric_fields(&["models"])])`).
- **Caveats and pitfalls**
  - Event name comparison must be exact equality, with no prefix or case normalization.
  - `LogEvents` builds the vocabulary only once in `init`, and reads are lock-free at runtime (`Arc<Vocabulary>`).
  - Numeric fields still require non-negative integers or finite non-negative floats; the existing `record_*` logic stays.
  - `MAX_FIELDS` (12), `MAX_SPANS` (8) and `MAX_TEXT_BYTES` (1024) are unchanged.
  - `Vocabulary::build` is called in LOG-3's `init`; tests in this task call it directly.
- **Tests** (the `tests` module of `redact.rs` and `layer.rs`)
  - `vocabulary_rejects_invalid_names`: `Bad.name`, `agent.`, `a.b.c`, a 97-byte name and the numeric field `task_id` each return `InvalidEvents`.
  - `registered_event_and_numeric_field_are_kept`: register `agent.task_started` and `models`; an event with `target: "agent"` keeps the message and `models = 3_u64`.
  - `event_from_other_crate_is_replaced`: the message `agent.task_started` with `target: "connectors"` becomes `log event`.
  - `unregistered_message_and_field_are_dropped`: an unregistered message becomes `log event`, and the unregistered numeric field `phase_count` is dropped.
  - `agent_run_id_accepts_only_uuid`: a UUID is kept; `run-1`, a path and `task-1` are dropped; a caller-written `run_id` is dropped.
- **Logging**　No new logging (this module does not log its own collection decisions). **i18n**　None.
- **master source**　None.
- **Completion criteria**　Common acceptance passes; `cargo test -p logging --locked --lib redact::tests layer::tests` reports all passing (at least 8); the dependency graph check outputs `0`.
- **Closed issue**　Closes `logging-event-vocabulary` together with LOG-1 and LOG-4 (also requiring the publish and rewrite tasks of each business crate, see the [app module specification](../../architecture/modules/app.md)).

### LOG-4
**Title**　Storage side: project filtering, graphics backend writes, export range upper bounds and summary event names

- **Purpose**　Complete database and writer-thread support for the new contracts: `project_id` filtering, `runs.gpu_backend` updates, the `to` upper bound of export ranges, and built-in event names for summary records.
- **Prerequisites**　LOG-1.
- **Files**
  - Modify `crates/logging/src/database.rs`: `query`, `runs`, new `set_gpu_backend`.
  - Modify `crates/logging/src/writer.rs`: new writer-thread commands and `Shared` methods, rename the summary record message.
- **Interfaces**
  - `Database::query`: when `query.project_id` has a value, append the condition `project_id = ?` (parameter binding).
  - `Database::runs`: take the intersection when `range.from()`, `range.to()` and `range.run()` all have values. Time conditions keep the original conditions (run started, panic observed, or a log falling inside the range), with the upper bound `runs.started_at <= to`; the `run()` condition is `runs.run_id = ?`. When all three are empty, return an empty result.
  - `Database::update_gpu_backend(&mut self, run_id: &str, backend: &str) -> Result<(), StorageFailure>`: `UPDATE runs SET gpu_backend = ?2 WHERE run_id = ?1`; return `StorageFailure::Database` when the affected row count is not 1.
  - `Shared::set_gpu_backend(&self, backend: GpuBackend) -> Result<(), LogError>` (`pub(crate)`): send a command to the writer thread through the existing control channel and wait for confirmation (with a deadline, following the wait style of `flush`'s barrier mechanism); return `LogError::Worker` when the writer thread has stopped, and `LogError::Database` when the write fails.
  - Summary record: in `writer.rs`, change `message: "log delivery losses"` to `"logging.delivery_losses"`, with unchanged field names (`dropped_<level>`, `write_failed_<level>`).
- **Steps**
  1. Read the control-message enum of `flush` and the `Worker` main loop in `writer.rs`, add a `SetGpuBackend` command the same way, and have the writer thread execute `update_gpu_backend` with its own write connection.
  2. Add the `project_id` condition and `update_gpu_backend` in `database.rs`, and change `runs`.
  3. Change the summary record message and update the test in `writer.rs` that asserts `"log delivery losses"`.
  4. Write the tests.
- **Caveats and pitfalls**
  - Only the writer thread holds the write connection; do not open another write connection on the calling thread.
  - `gpu_backend` only comes from `GpuBackend::as_str`; the database layer accepts no arbitrary strings, and the caller guarantees validation.
  - `LIKE` and the existing `escape_like` are unchanged; `project_id` uses equality, not `LIKE`.
  - The `to` condition of `runs` filters runs by `started_at <= to`; the upper bound for log rows is still passed by `LogQuery::with_to` in LOG-5.
- **Tests** (the `tests` module of `database.rs` and `writer.rs`)
  - `project_filter_selects_only_matching_records`: write records for two projects; `with_project_id` returns only the matching project, and `next_cursor` is correct when combined with `with_limit(1)` pagination.
  - `runs_respect_from_to_and_run_intersection`: with three runs, combinations of `from`, `to` and `run` return the expected runs; all three empty returns empty.
  - `gpu_backend_update_is_visible_to_readers`: after `set_gpu_backend(GpuBackend::Metal)`, the read connection's `runs` contain `metal`; after the writer thread stops, return `Worker`.
  - `delivery_losses_use_builtin_event_name`: the changed summary record message is `logging.delivery_losses`.
- **Logging**　No additions. **i18n**　None.
- **master source**　None.
- **Completion criteria**　Common acceptance passes; `cargo test -p logging --locked --lib database::tests writer::tests` all pass; the dependency graph check outputs `0`.
- **Closed issue**　`logging-query-project-filter` (including LOG-1); closes `logging-run-evidence-api` together with LOG-1 and LOG-3.

### LOG-5
**Title**　Diagnostic export: fixed exports directory, range intersection, record limit and between-batch cancellation

- **Purpose**　Make export write only inside the log directory, with limits and cancellation for large log databases. Without it, export could write to any directory and could not be aborted.
- **Prerequisites**　LOG-1, LOG-4 (the new range semantics of `Database::runs`).
- **Files**　Modify `crates/logging/src/diagnostics.rs`.
- **Interfaces**
  - `pub(crate) fn export(reader: &Database, log_directory: &Path, range: &ExportRange, should_cancel: &dyn Fn() -> bool, id: &str) -> Result<DiagnosticsReport, LogError>`: the destination is fixed to `log_directory.join("exports")`, created inside the function with `DirBuilder` (Unix 0700; if it exists, validate that it is a non-symlink directory and that Unix permissions have no `0o077` bits); the export directory `openflow-diagnostics-<id>` keeps the existing exclusive creation and identity checks.
  - When all three parts of `range` are empty, return `LogError::Export`.
  - Cancellation: call `should_cancel()` before each batch query and before each file `create`; when true, run `cleanup()` and return `LogError::ExportCancelled`; when `cleanup()` fails, still return `ExportCancelled` (keep the replaced entries, following the existing cleanup checks).
  - Record limit: first count records in the range with `id <= highest_id` using the same filter as pagination; when it exceeds `range.max_records()`, take the `id` of the `max_records`-th newest record as the lower bound (`SELECT id ... ORDER BY id DESC LIMIT 1 OFFSET max_records-1`), merge that lower bound into the query's `cursor` (ascending, `id >= lower bound`), and set `DiagnosticsReport.truncated = true`.
  - Log query: `with_from`, `with_to` and `with_run_id` come from the range, with `with_limit(256)` and ascending order; `to_id` is the snapshot upper bound, as in the existing implementation.
  - `matches_range`: panic reports judge observation time by `from` and `to`; when `run` is non-empty, include only that run.
- **Steps**
  1. Read [module specification › diagnostic export](../../architecture/modules/logging.md#diagnostics-export).
  2. Change `Export::new`: the destination parameter becomes the log directory, and `exports/` is created first.
  3. Change `write_bundle`: empty range check, truncation lower bound, between-batch cancellation.
  4. Update the two existing tests and add the following tests.
- **Caveats and pitfalls**
  - `Database` queries need the internal fields `to_id` and `cursor` of `LogQuery`; the cursor means "`id >` cursor", so the lower bound uses `lower bound - 1` as the starting cursor.
  - Cancellation must be checked after a batch is fully written and before the next query; do not return in the middle of a `BufWriter` buffer, which would leave a partial line. Cleanup deletes all files created by this export.
  - When truncated, `record_count` equals the number of rows actually written, not the total.
  - Do not accept any caller path.
- **Tests** (the `tests` module of `diagnostics.rs`, using temporary directories and following the construction style of existing tests)
  - `export_is_created_under_exports_directory`: the parent of the returned `directory()` is `<log directory>/exports`, with Unix permissions 0700.
  - `empty_range_is_rejected`: `ExportRange::new()` returns `Export`, and no new files appear in the directory.
  - `max_records_keeps_newest_and_marks_truncated`: write 10 records with a limit of 3; `record_count == 3`, `truncated()` is true, and the written records are the 3 with the largest IDs in ascending order.
  - `from_to_and_run_intersect`: when a time range and a run ID are both given, only the intersection is exported.
  - `cancel_between_batches_cleans_up`: `should_cancel` returns true on its second call, the result is `ExportCancelled`, and the export directory and files are deleted; the existing test for replacing files stays.
  - `existing_directory_is_not_overwritten`: when a same-named export directory exists, return `Export`.
- **Logging**　No new logging (failures are logged by the caller). **i18n**　Keys `log.error.export`, `log.error.export_cancelled` and `log.export.truncated` are already listed in the handoff table of `docs/migration/tasks/logging.md`.
- **master source**　None.
- **Completion criteria**　Common acceptance passes; `cargo test -p logging --locked --lib diagnostics::tests` reports all passing (at least 8); the dependency graph check outputs `0`.
- **Closed issue**　Closes `logging-export-contract` together with LOG-1 and LOG-3.

### LOG-3
**Title**　Assembly: filter rule precedence, vocabulary validation, startup failure file, gpu and export wiring

- **Purpose**　Connect the internal interfaces of LOG-2, LOG-4 and LOG-5 to the public entry points, and implement `init` and the startup failure file. Without it, the public interfaces remain placeholders.
- **Prerequisites**　LOG-1, LOG-2, LOG-4, LOG-5.
- **Files**
  - Modify `crates/logging/src/handle.rs`.
  - Modify `crates/logging/tests/logging.rs` (exclusively; add the subprocess tests below).
- **Interfaces**
  - `init`: the initial filter rule takes the first usable value: a non-empty `OPENFLOW_LOG` that parses successfully via `filter()`, then `config.filter`. When `OPENFLOW_LOG` is non-empty but fails to parse, ignore it and use `FilterSource::EnvironmentRejected`; when valid, use `Environment`; otherwise `Configuration`. `Inner` stores `filter_source`. Vocabulary: `Vocabulary::build(&config.events)?`; on failure return `InvalidEvents`, and pass it to `StoreLayer::new`. `LogStatus.filter_source` is provided by `Inner`.
  - `set_filter`: when `filter_source == Environment`, return `LogError::FilterPinned` and do not reload; otherwise keep the existing behavior.
  - `set_gpu_backend`: call `Shared::set_gpu_backend`.
  - `export_diagnostics(range, should_cancel)`: call `diagnostics::export(&reader, &self.0.directory, &range, should_cancel, &new_run("").run_id)`.
  - `record_startup_failure(directory, app_version, failure)`: see "step 4" below.
- **Steps**
  1. Read [module specification › filter rule precedence](../../architecture/modules/logging.md#filter-rule-precedence) and [startup failure file](../../architecture/modules/logging.md#startup-failure-file).
  2. Change `init` and `Inner`. Ensure no subscriber is installed when `init` fails: all steps that can fail (filter, vocabulary, directory, `writer::spawn`) come before `set_global_default`, keeping the existing order.
  3. Change `set_filter`, `set_gpu_backend`, `export_diagnostics` and the source field of `status`.
  4. Implement `record_startup_failure`: validate `app_version` with `safe_version`; create `directory` with `DirBuilder` 0700 (`recursive(true)`); check the target path `directory/openflow-startup-failure.txt` with `symlink_metadata`, returning `LogError::Directory` if it exists and is not a regular file or has a Unix link count other than 1; write `directory/openflow-startup-failure.txt.tmp` with `create_new` (Unix 0600, first deleting a leftover same-named temporary file), with five fixed lines `version=`, `os=`, `arch=`, `failure=` (`failure.to_string()`), `at=` (`now_micros()`), then `sync_data` and `rename` to the target; any failing step returns `LogError::Directory` and best-effort deletes the temporary file. Use `std::env::consts` for `os` and `arch`, restricted to `macos|windows|linux` and `x86|x86_64|arm|aarch64`, otherwise `unknown`.
  5. Add tests in `tests/logging.rs`.
- **Caveats and pitfalls**
  - Global state can only be installed in subprocess tests; follow the existing `CHILD_MODE` mechanism in that file.
  - Set `OPENFLOW_LOG` in the subprocess with `Command::env`; do not change environment variables in the test process.
  - The startup failure file content must not contain paths, environment variables or underlying error text.
  - Generally do not add new waits to `LogGuard`.
- **Tests** (`tests/logging.rs`, subprocess)
  - `environment_filter_wins_and_pins_set_filter`: `OPENFLOW_LOG=warn` and `with_filter("debug")`; `status().filter_source()` is `Environment`, `set_filter("info")` returns `FilterPinned`, and `debug` events do not enter the database.
  - `invalid_environment_filter_is_ignored`: `OPENFLOW_LOG=bad!!`; `init` succeeds with source `EnvironmentRejected`, and `set_filter("info")` succeeds.
  - `set_filter_applies_without_environment`: without the environment variable, `set_filter("error")` takes effect; invalid input returns `InvalidFilter` and keeps the old rule.
  - `invalid_events_fail_init`: `LogEvents::new(&["Bad.name"])` makes `init` return `InvalidEvents`, after which the same process can call `init` again (no global state is left behind).
  - `startup_failure_file_has_fixed_content`: called with `LogError::Directory`, the file has all five lines, contains no temporary directory path, and has Unix permissions 0600; a second call replaces it with new content.
  - `startup_failure_rejects_links` (Unix): when the target is a symlink or has a hard link count of 2, return `Directory` and leave the original file unchanged.
  - `gpu_backend_reaches_diagnostics`: after `set_gpu_backend(Dx12)`, the exported `runs.json` contains `"gpu_backend":"dx12"`.
  - `panic_then_clean_shutdown_reports_panic_observed`: follow the construction of the existing `clean_shutdown_takes_precedence_over_a_recorded_panic`, adding that `previous_run().panic_observed()` is true and `exit() == Clean`.
  - `export_goes_to_exports_directory_and_can_cancel`: the export directory is under `<log directory>/exports`; when the cancel callback returns true, the result is `ExportCancelled` with no leftovers.
  - The existing 7 integration tests keep passing.
- **Logging**　No new events. **i18n**　Keys per the handoff table: `log.error.filter_pinned`, `log.error.invalid_events`, `log.status.filter_environment_rejected`, `log.startup.unavailable`, `log.previous_run.panic_recorded`.
- **master source**　The startup failure recording idea comes from `master:apps/desktop/native/startupLauncher.cs` (`File.AppendAllText(app.log)`; write failures only append to the notice, and no notice is shown during update transactions). Keep: writing failures to a fixed location, and write failures not affecting the result; discard: message boxes (belong to `ui`), Chinese sentences, runtime download logic. No fixtures.
- **Completion criteria**　Common acceptance passes; `cargo test -p logging --locked --test integration logging::` all pass (the original 7 plus at least 9); the dependency graph check outputs `0`.
- **Closed issue**　`logging-filter-precedence`, `logging-startup-failure-file` (the `app`-side call is handled separately by app's fix task, and the issue can be archived only after that task completes); closes `logging-run-evidence-api` together with LOG-1 and LOG-4; closes `logging-export-contract` together with LOG-1 and LOG-5.

### LOG-6
**Title**　Verification: diagnostic export duration, peak memory and cancellation response on a log database near 500 MB

- **Purpose**　Confirm that the default record limit and between-batch cancellation work at real capacity.
- **Prerequisites**　LOG-3, LOG-5.
- **Files**　Modify `crates/logging/src/diagnostics.rs`, adding an `#[ignore]` test only inside the `#[cfg(test)] mod tests` at the end of the file.
- **Interfaces**　Add the test `threshold_export_phase`, controlled by environment variables: `OPENFLOW_LOG_THRESHOLD_DIR` (working directory, required), `OPENFLOW_LOG_THRESHOLD_PHASE` (`build`, `export`, `cancel`), `OPENFLOW_LOG_THRESHOLD_MAX` (optional, passed to `with_max_records`).
- **Steps**
  1. `build` phase: create the database at `<DIR>/logs.db` with `database::open_writer`, insert one run, then write synthetic records in batches of 500 with `write_batch` (message `logging.threshold`, each with 8 numeric fields in `fields`, about 300 bytes) until `logs.db` plus the WAL reaches at least 480,000,000 bytes; then do nothing besides `maintain`, and print the row count and file sizes.
  2. `export` phase: open the same database with `database::open_reader`, call `export` with the range of that run and `should_cancel` always false, and print the duration, `record_count`, `truncated` and the export directory size.
  3. `cancel` phase: same, with `should_cancel` returning true 1 second after start, and print the time from setting the flag to the function returning.
  4. After each phase, assert that the original database byte count matches the value at the end of the `build` phase.
- **Caveats and pitfalls**
  - The test must be `#[ignore]`; regular `cargo test` does not run it.
  - Measure peak memory with `time` outside the process running the test binary, not outside `cargo`, which would include the compiler.
  - Use debug builds only (required by the root `AGENTS.md`); if the duration exceeds the target, `--release` may be used "solely to reproduce a performance problem", with the choice noted in the record.
  - All data is synthetic and contains no real content.
- **Tests / run commands** (macOS and Linux; Windows not required)
  ```sh
  DIR=$(mktemp -d)
  BIN=$(cargo test -p logging --locked --lib --no-run --message-format=json | jq -r 'select(.executable != null and .target.name == "logging") | .executable')
  OPENFLOW_LOG_THRESHOLD_DIR=$DIR OPENFLOW_LOG_THRESHOLD_PHASE=build "$BIN" diagnostics::tests::threshold_export_phase --ignored --nocapture
  OPENFLOW_LOG_THRESHOLD_DIR=$DIR OPENFLOW_LOG_THRESHOLD_PHASE=export /usr/bin/time -l "$BIN" diagnostics::tests::threshold_export_phase --ignored --nocapture
  OPENFLOW_LOG_THRESHOLD_DIR=$DIR OPENFLOW_LOG_THRESHOLD_PHASE=export OPENFLOW_LOG_THRESHOLD_MAX=1000000 /usr/bin/time -l "$BIN" diagnostics::tests::threshold_export_phase --ignored --nocapture
  OPENFLOW_LOG_THRESHOLD_DIR=$DIR OPENFLOW_LOG_THRESHOLD_PHASE=cancel "$BIN" diagnostics::tests::threshold_export_phase --ignored --nocapture
  ```
  On Linux replace `/usr/bin/time -l` with `/usr/bin/time -v` and read "Maximum resident set size".
- **Expected results (targets; the implementer confirms against measurements and updates the performance row of the module specification acceptance)**　At the default limit (100,000), export takes ≤ 60 seconds with peak resident memory ≤ 256 MiB; at a limit of 1,000,000 it takes ≤ 300 seconds with peak resident memory ≤ 256 MiB; cancellation responds within ≤ 2 seconds; the original database byte count is unchanged after each phase. When targets are exceeded, adjust the default and maximum limits of `ExportRange` and update [module specification › diagnostic export](../../architecture/modules/logging.md#diagnostics-export).
- **Logging**　None. **i18n**　None.
- **master source**　None.
- **Completion criteria**　Common acceptance (`cargo test -p logging --locked` does not run `#[ignore]` tests and still passes); the commands above run once each on macOS and Linux, and the data is written into the performance row of the module specification acceptance.
- **Closed issue**　`logging-diagnostics-export`.

### LOG-7
**Title**　Verification: production call latency, queue saturation, writer-thread blocking and 7-day retention query latency

- **Purpose**　Provide data for "logging does not block callers". Without it there is no way to judge whether the bounded queue and drop policy meet the performance thresholds.
- **Prerequisites**　LOG-2, LOG-3, LOG-4.
- **Files**
  - Create `crates/logging/tests/load.rs`: subprocess load tests, all `#[ignore]`.
  - Modify `crates/logging/src/database.rs`: add only the `#[ignore]` test `seven_day_query_latency` in the `tests` module at the end.
- **Interfaces**　`tests/load.rs` follows the subprocess pattern of `tests/logging.rs` (the environment variable `OPENFLOW_LOG_TEST_MODE` selects a profile): `off` (filter rule `error`, calling `info!` 1 million times), `steady` (200,000 `info!` calls with the registered event `logging.load`, with intervals ≤ 50 microseconds), `saturated` (2 million `info!` calls with no interval), `blocked` (another thread opens the same `logs.db` with `rusqlite` and holds `BEGIN IMMEDIATE` for 5 seconds, during which 200,000 calls are produced; after release `flush(10 seconds)`, then drop the guard). Each profile records the duration of each call (`Instant`), outputs p50, p99 and the maximum, the per-level drop counts and write-failure counts from `status()`, the flush result and the guard drop duration.
- **Steps**
  1. Create `tests/load.rs` with one `#[ignore]` test per profile, calling `init` in a subprocess (`with_stderr(false)`, `with_events` registering `logging.load`).
  2. In the tests of `database.rs`, synthesize 7 days of data with `Database::write_batch` (2 million rows, times evenly distributed over 7 days, `project_id` taking 20 values, messages containing a few rare keywords), and measure the duration of these queries: `with_text("RARE_KEYWORD")`, `with_project_id(p)`, `with_task_id(t)`, 10 runs each taking p95, printed; read peak memory with `/usr/bin/time`.
  3. Write the measured data into the performance row of the module specification acceptance.
- **Caveats and pitfalls**
  - The global subscriber can only be installed in a subprocess; the parent test only launches the subprocess and reads its standard output.
  - The `blocked` profile opens the database directly with `rusqlite` at `logs.db` in the log directory; the locking thread uses `busy_timeout` 0 and `COMMIT`s after 5 seconds.
  - Do not write anything to real user directories; use temporary directories throughout.
  - GPUI input-to-paint latency is not part of this task; it is measured by the verification task after `app` and `ui` are connected (see the [app module specification](../../architecture/modules/app.md)), and `logging-performance` can be archived only after that data is written into acceptance.
- **Tests / run commands**
  ```sh
  cargo test -p logging --locked --test integration load:: -- --ignored --nocapture --test-threads=1
  BIN=$(cargo test -p logging --locked --lib --no-run --message-format=json | jq -r 'select(.executable != null and .target.name == "logging") | .executable')
  /usr/bin/time -l "$BIN" database::tests::seven_day_query_latency --ignored --nocapture
  ```
- **Expected results (targets; the implementer confirms against the migration plan baseline)**　For `off`, p99 per call ≤ 5 microseconds; for `steady` and `saturated`, p99 ≤ 1 millisecond and maximum ≤ 50 milliseconds; for `saturated` and `blocked`, drop counts are greater than 0 while the process does not crash and status is queryable; for `blocked`, `flush` after the lock is released returns `Written` or `Degraded` rather than hanging, and dropping the guard takes ≤ 3.5 seconds; keyword queries have p95 ≤ 2 seconds, and `project_id` and `task_id` filters p95 ≤ 500 milliseconds. When exceeded, adjust queue capacity and batch commits in that order, and only then evaluate FTS5 or `project_id`/`task_id` indexes.
- **Logging**　None. **i18n**　None.
- **master source**　None.
- **Completion criteria**　The commands above run once each on macOS and Linux, and the data is written into the module specification acceptance; `cargo test -p logging --locked` still passes without `#[ignore]` tests.
- **Closed issue**　`logging-performance` (including GPUI input latency data); provides query durations for `logging-query-project-filter`.

### LOG-8
**Title**　Verification: Windows and Linux permissions, file locking and WAL, plus recovery after forced process kill and power loss

- **Purpose**　Obtain evidence for non-macOS platforms and power-loss scenarios. Without it, reliability claims for logging in these scenarios cannot be made.
- **Prerequisites**　LOG-3.
- **Files**
  - Create `crates/logging/tests/platform.rs`: `#[cfg(windows)]` and `#[cfg(target_os = "linux")]` platform tests.
  - Create `crates/logging/tests/power_loss.rs`: a two-phase `#[ignore]` test.
- **Interfaces**
  - `platform.rs`: `windows_log_directory_acl_excludes_other_principals` (Windows only): create a temporary log directory, call `init`, then use `Command::new("icacls")` to get the ACL text of the directory, `logs.db` and `exports`, and assert that it contains no `Everyone`, `BUILTIN\Users` or `Authenticated Users`. `log_file_held_open_does_not_block_shutdown`: another process opens `fallback.log` exclusively (on Windows with `OpenOptions::share_mode(0)`, on Linux with `File::try_lock`); after writing a few events, drop the guard, and `LogGuard` cleanup returns within 4 seconds. `read_only_directory_degrades_without_panicking`: `init` on a read-only directory returns `Directory` or degrades successfully; calling `record_startup_failure` to another writable directory produces a file.
  - `power_loss.rs`: environment variables `OPENFLOW_LOG_POWER_DIR`, `OPENFLOW_LOG_POWER_PHASE` (`write` or `verify`). In the `write` phase, call `init`, write `logging.power` events with an increasing sequence number `count` at a fixed cadence, calling `flush(2 seconds)` every second, append the most recent `Written` sequence number to `acknowledged.txt` outside the directory (`sync_all`), and loop indefinitely until terminated. In the `verify` phase, open `logs.db` read-only, run `PRAGMA integrity_check`, read the maximum `count`, compare it with the last line of `acknowledged.txt`, and print the number of lost records.
- **Steps**
  1. Create the two test files, registering the event `logging.power` and the numeric field `count`.
  2. Add the commands to Windows and Linux CI (`windows-latest`, `ubuntu-latest`) (CI configuration is established by WS-9).
  3. Run the forced-kill and power-loss procedures and write the results into the module specification acceptance.
- **Caveats and pitfalls**
  - The temporary directory for the ACL test must be under `%LOCALAPPDATA%\Temp` (the default `std::env::temp_dir()`), otherwise inherited ACLs differ.
  - Power loss can only be simulated with a hard power-off on a virtual machine (such as `virsh destroy` or VirtualBox "power off"); do not use a clean shutdown.
  - Forced process kill: `kill -9` on Unix, `taskkill /F /PID` on Windows.
  - Do not use `unsafe` and do not write to real user directories.
- **Tests / run commands**
  ```sh
  cargo test -p logging --locked --test platform
  OPENFLOW_LOG_POWER_DIR=$DIR OPENFLOW_LOG_POWER_PHASE=write cargo test -p logging --locked --test power_loss -- --ignored --nocapture
  OPENFLOW_LOG_POWER_DIR=$DIR OPENFLOW_LOG_POWER_PHASE=verify cargo test -p logging --locked --test power_loss -- --ignored --nocapture
  ```
  The first line runs on `windows-latest` and `ubuntu-latest`. Between the second and third lines, terminate the second process first (forced kill), then repeat once each after a virtual machine power-off and restart.
- **Expected results**　All `platform` tests pass. In the `verify` phase `integrity_check` outputs `ok`; after a forced kill, lost records do not exceed those within one flush period; after power loss, record the loss range and write it into the module specification (`synchronous=NORMAL` may lose recent commits, but the database must not be corrupted).
- **Logging**　None. **i18n**　None.
- **master source**　None.
- **Completion criteria**　The commands above run on three platforms and the results are written into the module specification acceptance; platforms that fail are explicitly marked unsupported in the module specification.
- **Closed issue**　`logging-platform-coverage`.

### LOG-9
**Each business crate publishes `LOG_EVENTS` and rewrites logging call sites**

- **Purpose**　The event vocabulary is a closed set: when a call site's message is not a registered event name, the whole record is replaced with `log event`, losing almost all business events. This task registers the vocabulary in each crate and rewrites call sites.
- **Prerequisites**　LOG-3, and all in-module fixes of each crate merged: WS-8, CV-6, PRV-5, AG-9, CN-7, APP-9.
- **Files**　One commit each for `workspace`, `canvas`, `providers`, `agent`, `connectors` and `app`:
  - Publish `pub const LOG_EVENTS: LogEvents` in the crate root module (`crates/<crate>/src/<crate>.rs`).
  - Modify files under `crates/<crate>/src/*.rs` containing `logging::{trace,debug,info,warn,error}!` (list them with `grep -rln 'logging::\(trace\|debug\|info\|warn\|error\)!' crates/<crate>/src`).
  - Create `crates/<crate>/tests/log_events.rs`.
  - Modify `crates/app/src/startup.rs` to call `LogConfig::with_events` for each crate's `LOG_EVENTS` before `logging::init`.
- **Interfaces**　`LogEvents::new(&[...])` and `with_numeric_fields(&[...])`, see the [logging event vocabulary](../../architecture/modules/logging.md#event-vocabulary). Event names are `<crate>.<event>`, and the `<crate>` segment equals the name of the crate emitting the event.
- **Steps**
  1. List all logging calls in the crate and give each call an event name (a past-tense verb or a noun, lowercase with underscores), registering it in `LOG_EVENTS`.
  2. Change the call's message string to the event name itself; use only field names allowed by the vocabulary: `task_id`, `session_id`, `project_id`, `agent_run_id`, `state`, `status`, `error.code`, `error.id`, `error.causes`, and built-in or registered numeric fields. Use different event names to distinguish situations; do not widen the field whitelist.
  3. Change `run_id` in `agent` to `agent_run_id`.
  4. In `tests/log_events.rs`, initialize logging to a temporary directory, trigger each event of the crate (through the minimal success or failure path of its public API), and assert that the live ring contains no records replaced by `log event` and that every registered event name appears at least once.
- **Caveats and pitfalls**　Do not log prompts, replies, paths, URLs or secrets at `info` or above; `library/` packages do not depend on `logging`, and their events are registered on their behalf by `app` with `LogEvents::new`; do not add field names to bypass the whitelist.
- **Tests**　Each crate's `tests/log_events.rs`; the existing vocabulary syntax tests in `logging` keep passing.
- **Completion criteria**　For each crate: `cargo test -p <crate> --locked --test log_events`, `cargo clippy -p <crate> --all-targets --locked -- --deny warnings` and `cargo fmt --check` all pass.
- **Logging**　This task is itself the logging rewrite; no logging beyond the new events. **i18n**　None.
- **master source**　None.
- **Closed issue**　[logging-event-vocabulary](../../../archive/issues/logging-event-vocabulary.md) (together with LOG-1 and LOG-2).

## workspace

### WS-1

**Title**　Declare the new public types, error variants and placeholder signatures of workspace

- **Purpose**　Put all public items added by the module specification into the crate at once, so WS-2 to WS-8 only replace implementations and no longer edit `contracts.rs`, `workspace.rs`, `error.rs` or the manifest, avoiding parallel conflicts.
- **Prerequisites**　None. First read [workspace module specification "public interface"](../../architecture/modules/workspace.md#provided) and "events and errors".
- **Files**
  - Modify `crates/workspace/Cargo.toml`: change `serde_json = "1"` to `serde_json = { version = "1", features = ["preserve_order"] }`. `notify`, `zip`, `rustix` and `uuid` are already in the manifest and are unchanged.
  - Modify `crates/workspace/src/error.rs`: add variants `AmbiguousAlias`, `InvalidName`, `StaleCursor`, with stable codes `workspace.ambiguous_alias`, `workspace.invalid_name`, `workspace.stale_cursor` respectively.
  - Modify `crates/workspace/src/workspace.rs`: add `mod` lines for the four new files below.
  - Modify `crates/workspace/src/contracts.rs`: re-export all public types added by this task.
  - Create `crates/workspace/src/private_temporary.rs` (`PrivateTemporaryRoot`, `PrivateTemporaryDirectory`), `crates/workspace/src/directories.rs` (the `impl` block containing `DirectoryPageRequest`, `DirectoryPage`, `DirectoryCursor`, `open_or_create` and other methods), `crates/workspace/src/export.rs` (`ExportOptions`, `ExportSummary`, `ArchiveProgress`, `ArchiveProgressSink`, `project_directory_name`), `crates/workspace/src/settings_watch.rs` (`SettingsWatcher`, `SettingsChange`).
  - Modify `crates/workspace/src/files.rs`, `operations.rs`, `archive.rs`, `settings.rs`: only add placeholder methods, without changing existing code.
- **Interfaces**　All signatures follow the Rust code blocks of the module specification "Contracts" and are copied item by item, with nothing added or removed. Key points:
  - Value types (which can be fully implemented now): `WriteOptions` (`#[non_exhaustive]`, `Default`, methods `owner_only`, `with_cancel`, `with_expected_entry`), `DirectoryIdentity` (`as_str`, `parse`, where `parse` only validates the text shape), `ArchiveTreeEntry`, `ArchiveTreeInspection`, `ExportOptions`, `ExportSummary`, `ArchiveProgress`, `DirectoryPageRequest` (`new(limit)` clamps `limit` to 1 through 50), `DirectoryPage`, `DirectoryCursor`, `SettingsRevision`, `SettingsChange` (`#[non_exhaustive]`).
  - Handle types: `PrivateTemporaryRoot`, `PrivateTemporaryDirectory` and `SettingsWatcher` only define structs with private fields.
  - Placeholder methods (any returning `Result` has a placeholder body returning `Err(WorkspaceError::UnsupportedFilesystem)`): `WorkspaceRoot::open_or_create`, `Workspace::{read_limited, list_page, write_with_options, create_private_directory, open_directory_root, prepare_deletion_expecting, remove_stale_temporaries, stage_executable_archive, inspect_executable_archive, export_project_archive}`, `SettingsStore::{set_if, watch}`, `ProjectRegistry::{rename, scenes, register_scene, rename_scene, forget_scene}`, `PrivateTemporaryRoot::{open, sweep_abandoned, create_directory}`, `PrivateTemporaryDirectory::remove`, except the placeholder body of `project_directory_name` (see below).
  - Methods not returning `Result`: the `SettingsStore::revision` placeholder returns `SettingsRevision(None)`; `PrivateTemporaryDirectory::path` returns a reference to the `PathBuf` stored in the struct; the `SettingsWatcher::next` placeholder returns `None`; `project_directory_name` is not a placeholder in WS-1 but is implemented by WS-8, so WS-1 only declares the function in `export.rs` and returns the result of `WorkspacePath::parse("Openflow")` (success is known; handle the failure branch with `match` by returning the smallest valid path the function can construct, without `unwrap`).
- **Steps**
  1. Change the manifest, run `cargo build -p workspace` (without `--locked`) to update the lock file, and review that the `Cargo.lock` diff contains only the `serde_json` feature change.
  2. Add the three variants in `error.rs`, complete the stable code mapping and the expectations of the existing error code table tests.
  3. Create the four new files with types and placeholder methods; add `mod` in `workspace.rs`; add `pub use` in `contracts.rs`.
  4. Append placeholder methods at the end of `files.rs`, `operations.rs`, `archive.rs` and `settings.rs` (after the existing `impl` blocks and before `#[cfg(test)]`).
  5. Write unit tests for `WriteOptions`, `DirectoryPageRequest`, `DirectoryIdentity::parse` and `DirectoryCursor::parse`.
- **Caveats and pitfalls**
  - New enums and option structs must be `#[non_exhaustive]`, and public data types have private fields accessed through builders; this is the repository's public data type rule.
  - `DirectoryIdentity::parse` and `DirectoryCursor::parse` return `InvalidPath` and `StaleCursor` for shape errors, without panicking.
  - The `serde_json` feature takes effect uniformly across the whole cargo workspace; after the change run `cargo build --workspace --locked` to confirm other crates still compile.
  - Placeholder methods are replaced by WS-2 to WS-8, and the replacer must delete the placeholder body.
- **Logging and i18n**　No logging; the scaffolding performs no IO. i18n: the three new error codes need the `ui` keys `error.workspace.ambiguous_alias`, `error.workspace.invalid_name` and `error.workspace.stale_cursor` (default `en` and `zh-CN` texts are filled in by the `ui` work order); the legacy version has no corresponding keys.
- **master source**　None; pure contracts.
- **Closed issue**　None; provides type prerequisites for `workspace-contract-gaps.md`, `workspace-settings-external-change.md`, `workspace-published-file-mode.md` and `workspace-hard-link-alias.md`.
- **Tests**　Unit tests in `crates/workspace/src/contracts.rs`: `write_options_default_is_not_owner_only`, `directory_page_limit_is_clamped_to_fifty`, `directory_identity_rejects_malformed_text`, `directory_cursor_rejects_malformed_text`, `error_codes_are_stable` (assert the three new code strings).
- **Completion criteria**
  - `cargo fmt --check` exits 0.
  - `cargo clippy -p workspace --all-targets --locked -- --deny warnings` exits 0.
  - `cargo test -p workspace --locked` all pass and include the five new tests above.
  - `cargo build --workspace --locked` exits 0.
  - The dependency graph check outputs `logging,types`.

### WS-2

**Title**　Hide staging names, clean up leftover staging artifacts and unify published file permissions

- **Purpose**　Staging files and directories are not user data and must be invisible to enumeration, watching and copying; crash leftovers need a safe cleanup entry point. At the same time, make the write option (`owner_only`) usable and pin down with tests that published files are always `0600` on Unix.
- **Prerequisites**　WS-1.
- **Files**
  - Modify `crates/workspace/src/files.rs`: `list` filtering; implement `write_with_options`; make `write` and `write_checked` call through default `WriteOptions` internally.
  - Modify `crates/workspace/src/operations.rs`: copy traversal filtering; implement `remove_stale_temporaries`; create a `pub(crate) fn is_temporary_name(name: &str) -> bool` shared by all sites.
  - Modify `crates/workspace/src/watch.rs`: watch event filtering.
  - Modify `crates/workspace/tests/{files,operations,watch,archive}.rs`.
- **Interfaces**
  - `pub(crate) fn is_temporary_name(name: &str) -> bool`: returns true for `.openflow-<UUID>.tmp`, `.openflow-<UUID>.stage` and `.write-<UUID>.tmp`, where `<UUID>` is a 36-character lowercase hyphenated UUID; returns false for other names (including names starting with `.openflow-` but with the wrong shape). Callers: `list`, `list_page` (WS-4), `watch`, `export_project_archive` (WS-8) and project copy.
  - `Workspace::remove_stale_temporaries(&self, older_than: Duration, cancel: &CancellationToken) -> Result<u64, WorkspaceError>`: traverse the project tree and delete regular files and `.stage` directories whose names satisfy `is_temporary_name` and whose last modification time is earlier than `now - older_than`, returning the number of deleted entries. Caller: `app` calls it after acquiring the editing lease, with a retention of 24 hours.
  - `Workspace::write_with_options(&self, path, bytes, mode, options: WriteOptions) -> Result<FileRevision, WorkspaceError>`.
- **Steps**
  1. Read `write_prepared` in `files.rs` (with the existing internal `permissions: Option<u32>` parameter, defaulting to `0o600`). Make `write_with_options` call the same internal path; `owner_only` uses `0o600` on Unix (already the default); `with_cancel` replaces the caller's token with its own; `with_expected_entry` is equivalent to `write_checked`.
  2. Add `is_temporary_name` in `operations.rs`. Write it as manual parsing: after matching the prefix and suffix, parse the middle part with `uuid::Uuid::parse_str` and require that its lowercase hyphenated form equals the original text.
  3. In the per-entry loop of `list` (`files.rs`), `continue` for entries where `is_temporary_name(name)` is true, immediately after the existing skip for unrepresentable entries.
  4. On event paths in `watch.rs`, drop events whose last name segment satisfies `is_temporary_name`; do not change other events.
  5. In the recursive copy traversal of `operations.rs`, skip these names likewise.
  6. Implement `remove_stale_temporaries`: traverse directory by directory with the already opened project root handle (not following links); for each entry satisfying the name and age conditions, first confirm with `symlink_metadata`-style handle metadata that it is a regular file or directory, then delete it; `.stage` directories are removed with a recursive delete that does not follow links (removing anything inside regardless of type, never entering symlinks); check cancellation on every iteration.
  7. Write code for the following tests, run them and fix issues.
- **Caveats and pitfalls**
  - Staging and destruction paths themselves must not reclaim directories by name; only `remove_stale_temporaries` may, and the caller guarantees it already holds the project's editing lease; this function does not check the lease (the lease is held by `app`), and documentation comments go in the specification, not the code.
  - Age uses the file's last modification time; future times caused by clock rollback are treated as "not old enough" and are not deleted.
  - Do not treat every name with the `.openflow-` prefix as temporary: users may have files with the same prefix. The full UUID shape must match.
  - The Windows branch is outside this task's scope; platform calls keep the existing `cfg(unix)` structure.
  - The Windows implementation of the `owner_only` write option returning `UnsupportedFilesystem` comes after the Windows approach is decided (see the module specification's "open questions"); this task implements only the Unix path and leaves the Windows path at the existing default behavior.
- **Logging and i18n**　`remove_stale_temporaries` logs one `info` when it ends: message `stale temporaries removed`, fields `count`, `duration_ms`, inheriting the caller's project session span; a single entry deletion failure is logged at `warn` with the field `error.code`, without paths. i18n: no new user-visible text.
- **master source**　`writeAtomic` in `master:packages/file/src/index.ts` (temporary name `.write-<UUID>.tmp`, default mode `0600`). Keep: the default `0600` and the temporary name convention. Discard: the Node and Bun forwarding layer.
- **Closed issue**　`workspace-temporary-file-visibility.md`, `workspace-published-file-mode.md` (Unix part).
- **Tests**
  - `crates/workspace/tests/operations.rs`: `list_hides_temporary_names`, `copy_skips_temporary_names`, `stale_temporaries_older_than_threshold_are_removed`, `stale_temporaries_newer_than_threshold_are_kept`, `stale_cleanup_does_not_follow_symlinks_inside_stage_directory` (place a symlink to a temporary directory outside the project inside a `.stage` directory and assert the outside directory's content is preserved), `names_with_openflow_prefix_but_bad_uuid_are_kept`.
  - `crates/workspace/tests/watch.rs`: `temporary_names_do_not_emit_events`.
  - `crates/workspace/tests/files.rs`: `written_file_mode_is_owner_only`, `overwrite_resets_mode_to_owner_only` (create a `0644` file first, then overwrite and assert `0600`), `write_with_options_cancel_before_publish_leaves_old_content`.
  - `crates/workspace/tests/archive.rs`: `unpacked_files_are_owner_only`.
- **Completion criteria**
  - `cargo fmt --check` and `cargo clippy -p workspace --all-targets --locked -- --deny warnings` exit 0.
  - `cargo test -p workspace --locked` passes, and all new tests appear in the `ok` list of the output.
  - The dependency graph check outputs `logging,types`.

### WS-3

**Title**　Register structural permits for missing leaves under the deepest existing ancestor directory identity

- **Purpose**　`Assets/New.txt` and `assets/new.txt` are the same target on a case-insensitive volume, yet different spellings get two structural permits and can run concurrently, breaking mutual exclusion.
- **Prerequisites**　WS-2 (also modifies `files.rs`).
- **Files**　Modify `crates/workspace/src/access.rs` (structural permit keys), `crates/workspace/src/files.rs` (`resolve_lock_path` returns the ancestor identity), `crates/workspace/tests/operations.rs`.
- **Interfaces**　The structural permit key in `access.rs` changes from a normalized string to the enum `StructuralKey::Existing(String)` and `StructuralKey::Missing { ancestor: WorkspaceEntryKey }`, where `ancestor` is the directory entry key of the deepest existing ancestor directory (the identity from `platform.rs`). Under the same `ancestor`, any two structural operations containing missing path segments exclude each other, and the later one returns `WorkspaceError::Busy`. This type is crate-internal and does not enter the public contract.
- **Steps**
  1. Read `resolve_lock_path` in `files.rs`: it resolves existing path segments to the real on-disk name one by one, stopping at the first missing segment.
  2. Make it return both the "resolved on-disk name prefix" and the "directory entry key of the deepest existing ancestor directory", and indicate the number of remaining missing segments.
  3. In the structural permit registry of `access.rs`: when the remaining segment count is 0 use `Existing(on-disk name path)`; when greater than 0 use `Missing { ancestor }`. Intersection rules: `Missing` intersects any `Missing` with the same `ancestor`; `Missing` and an `Existing` within its subtree cannot appear at the same time (because the ancestor of `Existing` already exists, and in deeper paths its prefix is that `ancestor`; the rule is: intersect if the `Existing` path has that ancestor path as a prefix).
  4. Update all call sites and write the tests.
- **Caveats and pitfalls**
  - Directory entry keys come from filesystem identity; do not concatenate lowercase paths or inode numbers.
  - Return `Busy` rather than waiting: the existing semantics of structural operations are to return `Busy` immediately on intersection.
  - Do not let a permit for a missing leaf cross a symbolic link: `resolve_lock_path` already returns an error on links, and that must stay.
  - On case-sensitive volumes `Assets/New.txt` and `assets/new.txt` are different targets, but by this rule they still exclude each other under the same ancestor; this is a conservative outcome accepted by the design, and tests should get `Busy` on both kinds of volume.
- **Logging and i18n**　No logging (`Busy` is logged when the caller handles it); no new i18n (`workspace.busy` already exists).
- **master source**　`lockWorkspaceFiles` in `master:apps/server/src/utils/workspace/files.ts` (locking intersecting paths). Keep: intersection means mutual exclusion. Discard: judging by string prefix (does not hold on case-insensitive volumes).
- **Closed issue**　`workspace-structural-alias-intersection.md`.
- **Tests**　`crates/workspace/tests/operations.rs`: `alias_spelled_missing_leaf_conflicts` (two tasks call `create_directory` on `Assets/New.txt` and `assets/new.txt` respectively; use a barrier so the first holds the permit and the second returns `Busy`), `missing_leaves_in_different_parents_do_not_conflict`, `existing_target_alias_still_resolves_to_disk_spelling`.
- **Completion criteria**
  - `cargo fmt --check` and `cargo clippy -p workspace --all-targets --locked -- --deny warnings` exit 0.
  - `cargo test -p workspace --locked` passes.
  - The dependency graph check outputs `logging,types`.

### WS-4

**Title**　Data directory creation, asset library root, paginated search, private temporary root and deletion identity comparison

- **Purpose**　`app` and `connectors` need to create data directories, use `assets/` as an independent root, paginate asset searches, create private directories for browser profiles and sweep them at startup, and delete directories by recorded identity.
- **Prerequisites**　WS-2 (`is_temporary_name`, `operations.rs`), WS-3 (permit model), WS-6 (`directory_identity` in `platform.rs`).
- **Files**　Modify `crates/workspace/src/directories.rs`, `src/private_temporary.rs`, `src/operations.rs` (`prepare_deletion_expecting`); create `crates/workspace/tests/directories.rs`, `tests/private_temporary.rs`.
- **Interfaces**　All signatures follow WS-1; rules are in [module specification "data directories, asset library and private temporary root"](../../architecture/modules/workspace.md#data-directory-asset-library-and-private-temporary-root). Key points:
  - `WorkspaceRoot::open_or_create(path)`: the path must be absolute (otherwise `InvalidPath`); create missing directories level by level with new directories at `0700`, leaving existing directory permissions unchanged; when the final target exists but is not a directory return `AlreadyExists`, and when it is a link return `Symlink`.
  - `Workspace::create_private_directory(path)`: create `0700` directories level by level inside the root by the same rules.
  - `Workspace::open_directory_root(path)`: open a subdirectory relative to the handle, returning a `WorkspaceRoot` that shares the coordinator with the parent root.
  - `Workspace::read_limited(path, max_bytes, cancel)`: check the limit in both the metadata phase and the chunked read phase, returning `FileTooLarge` (the variant already exists) when exceeded.
  - `Workspace::list_page(path, request, cancel)`: `limit` 1 through 50; scan at most 2000 entries per page; recurse when a search term is present (depth at most 64), returning only files whose lowercase name and path contain the term; entries are depth-first by path byte order; the cursor binds the root identity, the starting directory and the search term, and records the last returned path.
  - `Workspace::prepare_deletion_expecting(target, recursive, expected: &DirectoryIdentity)`: return `Conflict` when the current directory identity differs from `expected`.
  - `PrivateTemporaryRoot::open(data_directory: &WorkspaceRoot)`: create or open `tmp/` (`0700`).
  - `PrivateTemporaryRoot::create_directory(prefix)`: create `<prefix>-<UUID>/`, creating an `.owner` file inside and holding an exclusive `File::try_lock` on it until the `PrivateTemporaryDirectory` is removed or dropped. `prefix` must be a single valid path segment.
  - `PrivateTemporaryRoot::sweep_abandoned(cancel)`: delete only directories whose `.owner` lock can be acquired (the owner has exited) and directories missing `.owner` that were created more than 60 seconds ago; deletion does not follow links, and links, sockets and so on inside a directory are removed directly; returns the deletion count.
  - `PrivateTemporaryDirectory::{path, remove}`: `remove` cleans up explicitly and reports failures; dropping schedules background cleanup.
- **Steps**
  1. `open_or_create`: process the absolute path segment by segment, confirming that existing segments are directories without following links, and calling `mkdir` (`0700`) for missing ones; finally open it the same way as the existing `open` handle.
  2. `create_private_directory`, `open_directory_root`: reuse the WS-3 structural permits, then open relative to the handle after creation.
  3. `read_limited`: read metadata first and return over-limit immediately when larger than `max_bytes`; then read in chunks accumulating the total, stopping when over the limit.
  4. `list_page`: use a depth-first iterator; the cursor content encodes "root identity, starting directory, search term, last path" using URL-safe base64 or hex text; a parse failure, root identity mismatch, or directory or search term mismatch returns `StaleCursor`. Continuation starts after the last path (from the first entry whose path byte order is greater). Skip names where `is_temporary_name` is true.
  5. `prepare_deletion_expecting`: first obtain the target's current identity with WS-6's `directory_identity`, compare it with `expected`, and only on a match follow the existing `prepare_deletion` path.
  6. `PrivateTemporaryRoot`: `create_directory` first creates the directory, then creates and locks `.owner` (`std::fs::File::try_lock`, stable in Rust 1.89), storing the lock file handle in `PrivateTemporaryDirectory`. `sweep_abandoned` tries to open and `try_lock` `.owner` for each subdirectory: acquiring the lock means the owner has exited, so delete it; failing to acquire it skips it; when `.owner` is missing, check whether the directory's modification time is older than 60 seconds.
  7. Write the tests.
- **Caveats and pitfalls**
  - Multiple Openflow processes can run at the same time, so `tmp/` must not be cleared unconditionally at startup, which would delete browser profile directories still in use by another process; liveness must be determined by the `.owner` lock.
  - Do not use `lock()` (blocking) on the `.owner` lock file; use only `try_lock`.
  - Deletion must not follow symbolic links: browser profile directories may contain links to the outside or sockets; use a recursive delete that does not follow links, and `unlink` non-regular entries directly.
  - Pagination's "after the last path" must use the same comparison rule as sorting, otherwise pages repeat or skip entries.
  - The cursor is opaque and callers must not parse it; it must not contain absolute paths.
  - On Windows, related calls return `UnsupportedFilesystem` until the approach is decided.
- **Logging and i18n**　`sweep_abandoned` logs one `info`: message `private temporary directories swept`, fields `count`, `duration_ms`; a single deletion failure is logged at `warn` with the field `error.code`. Otherwise no logging. i18n: `StaleCursor` is already registered by WS-1; no additions.
- **master source**　`master:apps/server/src/utils/workspace/index.ts` (`getWorkspaceRoot`, `0700`); `master:apps/server/src/utils/assets/index.ts` (`getAssetsDirectory`, `readAssetFile`, `queryAssets`: at most 50 per page, default 20, at most 2000 scanned, recursion depth 64, lowercase name and path substring, cursor binding directory and search term). Keep: these limits and semantics. Discard: the in-process iterator cache and the HTTP shell; browser profile directories are a new requirement with no legacy counterpart.
- **Closed issue**　`workspace-contract-gaps.md`, `workspace-executable-archive.md` (deletion identity part; the rest is completed by WS-5).
- **Tests**
  - `crates/workspace/tests/directories.rs`: `open_or_create_builds_missing_parents_with_owner_only_mode`, `open_or_create_rejects_symlink_leaf`, `open_directory_root_shares_coordinator`, `read_limited_rejects_by_metadata`, `read_limited_rejects_while_streaming`, `list_page_caps_limit_at_fifty`, `list_page_scan_cap_returns_cursor`, `list_page_search_is_recursive_and_case_insensitive`, `list_page_depth_cap_is_sixty_four`, `list_page_cursor_survives_insertions_without_duplicates`, `list_page_cursor_with_other_query_is_stale`, `prepare_deletion_expecting_rejects_replaced_directory`.
  - `crates/workspace/tests/private_temporary.rs`: `create_directory_holds_owner_lock`, `sweep_skips_directory_locked_by_live_holder` (holding the lock through another handle in the same test), `sweep_removes_directory_of_exited_holder` (created by a subprocess that is then `kill -9`ed, launching the test's own helper mode with `std::process::Command`), `sweep_removes_symlinks_and_sockets_inside`, `sweep_keeps_young_directory_without_owner_file`.
- **Completion criteria**
  - `cargo fmt --check` and `cargo clippy -p workspace --all-targets --locked -- --deny warnings` exit 0.
  - `cargo test -p workspace --locked --test integration -- directories:: private_temporary::` reports all passing; then `cargo test -p workspace --locked` passes.
  - The dependency graph check outputs `logging,types`.

### WS-5

**Title**　Staging and directory tree inspection of executable bundles

- **Purpose**　`connectors`' MCPB installation needs to publish an executable directory tree and confirm before launch that the tree on disk is still the tree as installed.
- **Prerequisites**　WS-4 (including the `directory_identity` provided by its transitive prerequisite WS-6).
- **Files**　Modify `crates/workspace/src/archive.rs`, `crates/workspace/tests/archive.rs`.
- **Interfaces**　`stage_executable_archive(&self, archive: &[u8], target: &WorkspacePath, limits: ArchiveLimits, executable_entries: &[WorkspacePath], cancel) -> Result<StagedProject, WorkspaceError>` and `inspect_executable_archive(&self, target, limits, executable_entries, cancel) -> Result<ArchiveTreeInspection, WorkspaceError>`; rules are in [module specification "executable bundles"](../../architecture/modules/workspace.md#executable-bundles).
- **Steps**
  1. Read the existing project archive staging in `archive.rs` (per-entry validation, per-segment write synchronization, exclusive publication). Make executable bundles reuse the same staging and `StagedProject::publish`, adding the parameter `executable_entries`.
  2. Validate `executable_entries`: each must appear in the archive, be a regular file (not a directory, link or reparse point), and not duplicate another after case folding; violations return `InvalidPath` (not in the archive or duplicate) or `UnsupportedEntry` (directory or link).
  3. Unix permissions: the staging directory and all subdirectories `0700`, regular files `0600`, whitelisted files `0700`; use explicit `fchmod` and do not rely on umask.
  4. `inspect_executable_archive`: traverse the published directory with capability handles, computing SHA-256 for each regular file and recording the relative path, hash and execute bit (whether the execute bit is present, and true only when it is in the whitelist; do not read modes from the archive), sorted by path byte order; reject links, reject abnormal permissions (directories not `0700`, files not `0600`/`0700`), return `ArchiveLimit` when `ArchiveLimits` are exceeded, and return `Conflict` when the directory identity changes during traversal. Return `ArchiveTreeInspection::identity` as the `DirectoryIdentity` consistent before and after traversal.
  5. Write the tests.
- **Caveats and pitfalls**
  - The execute bit must not come from the Unix mode carried by ZIP entries, which is untrusted input; use only `executable_entries`.
  - Tree digest encoding and comparison belong to `connectors`; this task does not interpret entry meanings or implement digest concatenation.
  - Leftovers in the staging directory are cleaned only by `remove_stale_temporaries` (WS-2), and failure paths clean only the staging directory that this run confirms it owns.
  - On Windows the approach for validating "current user only" belongs to the module specification's "open questions"; return `UnsupportedFilesystem` before it is decided.
  - On case-insensitive volumes two entries differing only in case would overwrite each other, so duplicates must be detected by folded name during staging and rejected.
- **Logging and i18n**　Reuse the project archive's `info` (successful entry count, bytes, `duration_ms`); no new i18n (existing error codes are used).
- **master source**　No legacy counterpart (MCPB is a new feature); the project archive ZIP rules are kept: `master:apps/server/src/routes/workspaces/clone.ts` (limit 512 MiB, 20,000 entries). The executable bundle limits are passed by `connectors` through `ArchiveLimits` (50 MiB compressed, 200 MiB expanded, 20,000 entries).
- **Closed issue**　`workspace-executable-archive.md`.
- **Tests**　`crates/workspace/tests/archive.rs`: `executable_archive_sets_expected_modes`, `executable_entry_missing_from_archive_is_rejected`, `executable_entry_that_is_directory_is_rejected`, `executable_entry_that_is_symlink_is_rejected`, `case_duplicate_executable_entries_are_rejected`, `inspect_reports_sorted_digests_and_executable_bits`, `inspect_detects_replaced_file_content`, `inspect_detects_changed_directory_identity`, `inspect_rejects_symlink_and_bad_mode`, `stage_cancel_leaves_no_target`.
- **Completion criteria**
  - `cargo fmt --check` and `cargo clippy -p workspace --all-targets --locked -- --deny warnings` exit 0.
  - `cargo test -p workspace --locked --test integration archive::` passes.
  - The dependency graph check outputs `logging,types`.

### WS-6

**Title**　Hard link alias spellings return AmbiguousAlias

- **Purpose**　When the same inode has multiple hard links and the requested name is not the on-disk spelling, the current code returns an ambiguous `UnsupportedFilesystem` that callers cannot distinguish and retry.
- **Prerequisites**　WS-3 (also modifies `files.rs`).
- **Files**　Modify `crates/workspace/src/platform.rs`, `crates/workspace/src/files.rs`, `crates/workspace/tests/paths.rs`, `crates/workspace/tests/files.rs`.
- **Interfaces**　Real name resolution in `platform.rs` (`actual_name_for_identity`) returns `WorkspaceError::AmbiguousAlias` when there are multiple candidates; requests using the on-disk spelling always succeed. Also add `pub(crate) fn directory_identity(handle) -> DirectoryIdentity` in `platform.rs` (generating a text form from the device number and object number) for WS-4 and WS-5, which is why WS-4 has WS-6 as a prerequisite.
- **Steps**
  1. Read the `candidate.is_some()` branch in `platform.rs`: change the returned error to `AmbiguousAlias`.
  2. Confirm that when the requested name exactly equals one candidate's on-disk spelling it is returned directly, without entering the ambiguity branch.
  3. Add the `directory_identity` helper (the internal text of `DirectoryIdentity` is `<device number hex>:<object number hex>`).
  4. Write the tests.
- **Caveats and pitfalls**
  - Ambiguity exists only when "the requested name is not the on-disk spelling"; an exact spelling must succeed, otherwise all hard-linked files would be unopenable.
  - `AmbiguousAlias` must not be swallowed into `NotFound` by other branches.
  - Behavior is the same on case-insensitive and case-sensitive volumes: exact comparison against the on-disk spelling takes priority.
  - `app`'s "retry with the spelling returned by `list`" belongs to `app`; this task does not implement it.
- **Logging and i18n**　No logging (errors go to the caller). i18n: the key `error.workspace.ambiguous_alias` is already registered by WS-1.
- **master source**　No legacy counterpart (the legacy version worked by path strings).
- **Closed issue**　`workspace-hard-link-alias.md`.
- **Tests**　`crates/workspace/tests/files.rs`: `hard_link_exact_spelling_reads_and_writes`, `hard_link_alias_spelling_is_ambiguous` (request names differing in case when there are two hard links on a case-insensitive volume), `ambiguous_alias_is_not_not_found`; `crates/workspace/tests/paths.rs`: `ambiguous_alias_error_code_is_stable`. On case-sensitive volumes alias spellings are genuine different names, so the related tests are skipped with `cfg` or runtime detection and print the reason.
- **Completion criteria**
  - `cargo fmt --check` and `cargo clippy -p workspace --all-targets --locked -- --deny warnings` exit 0.
  - `cargo test -p workspace --locked --test integration -- paths:: files::` passes.
  - The dependency graph check outputs `logging,types`.

### WS-7

**Title**　Settings revisions, conditional writes, external modification watching, and project and scene registration

- **Purpose**　`connectors`' approval digests and `app`'s settings queue need optimistic concurrency checks; user edits to settings outside the application must become visible immediately; project renaming and recent scenes need registration interfaces.
- **Prerequisites**　WS-1.
- **Files**　Modify `crates/workspace/src/settings.rs` (`revision`, `set_if`, new `ProjectRegistry` methods), `crates/workspace/src/settings_watch.rs` (`SettingsWatcher`), `crates/workspace/tests/settings.rs`.
- **Interfaces**　All follow the WS-1 signatures; rules are in [module specification "settings file and project list"](../../architecture/modules/workspace.md#settings-file-and-project-list). Key points:
  - `SettingsStore::revision()`: returns the `SettingsRevision` corresponding to the cache; empty when the file does not exist.
  - `set_if(expected, path, value)`: first compare `expected` with the cached revision; if different return `Conflict` without writing to disk; if equal, validate the disk revision per the `set` rules and write.
  - `SettingsStore::watch()`: watch `settings.json` in the data directory (directory level, non-recursive, only this name, ignoring events caused by its own writes), auto-`reload` after debouncing, send `SettingsChange::Reloaded(revision)` on success, keep the previous cache and send `ReloadFailed(error)` on read or parse failure; `watch` returns an error when the backend is unavailable.
  - `ProjectRegistry::rename(directory, name)`: trim whitespace, `InvalidName` for empty names, `NotFound` for unregistered directories, update the current project in the same directory in sync, and return the updated `ProjectEntry`.
  - `scenes()`, `register_scene(root)`, `rename_scene`, `forget_scene`: `sceneList` entries have the same shape as project entries (`directory`, `name`, `lastOpenedAt`); `register_scene` deduplicates by canonical directory and moves the entry to the front, preserving an existing name and defaulting to the directory name; each operation preserves unknown fields and the other list.
- **Steps**
  1. Read the existing `set` in `settings.rs`: it already validates the disk revision on write, and `SettingsRevision` only wraps that revision. Implement `revision` and `set_if`, reusing the internal write function of `set`.
  2. In `settings_watch.rs`, set up watching with `notify` (already in the manifest); after an event arrives, wait 200 milliseconds (debounce) and then call the internal `reload`; hand results to `SettingsWatcher::next` through a `tokio::sync::mpsc` channel; dropping `SettingsWatcher` cancels the watch task.
  3. For events caused by its own writes: record the revision of the most recent own write, and after the event-triggered `reload`, do not send `Reloaded` when the resulting revision equals the cache.
  4. Add the five methods to `ProjectRegistry`; reuse the read-modify-write and deduplication helpers inside `register`, and do not copy the normalization logic.
  5. Write the tests.
- **Caveats and pitfalls**
  - `serde_json` must enable `preserve_order` (declared by WS-1); order must also be preserved when running `cargo test -p workspace` alone, and tests should cover it with key-order assertions.
  - The watch task must not hold the settings write lock; `reload` and `set` are serialized by the existing mutex.
  - When `settings.json` content is corrupt, `reload` fails, the cache must be preserved and the original file must not be rewritten.
  - The `watch` debounce interval is an internal constant and is not exposed as a public option.
  - Do not log settings values or full paths.
- **Logging and i18n**　`watch` logs one `debug` each on setup and teardown; a successful automatic reload logs `info` (message `settings reloaded`, field `duration_ms`); failures log `warn` (field `error.code`). i18n: the `InvalidName` key is already registered; the interface notice key for `SettingsChange::ReloadFailed` is `settings.reload_failed` (default `en` and `zh-CN` texts are filled in by the `ui` work order; the legacy version has no corresponding key).
- **master source**　`master:apps/server/src/utils/conf/index.ts` (`conf` re-reads disk on every read, `watch: true`); `renameProject`, `addScene`, `renameScene`, `removeScene` in `master:apps/web/src/stores/workspace.ts`; `master:apps/web/src/stores/settings.ts`. Keep: re-read and watch semantics, names trimmed and not empty, scenes and projects stored separately. Discard: the browser `localStorage` adapter.
- **Closed issue**　`workspace-settings-external-change.md`, `workspace-registry-rename-scenes.md`.
- **Tests**　`crates/workspace/tests/settings.rs`: `revision_changes_after_set`, `set_if_with_stale_revision_conflicts_without_writing`, `set_if_with_current_revision_writes`, `external_edit_emits_reloaded`, `corrupt_external_edit_emits_reload_failed_and_keeps_cache`, `own_write_does_not_emit_reloaded`, `key_order_is_preserved_when_only_workspace_is_built`, `rename_trims_and_rejects_blank_name`, `rename_unknown_directory_is_not_found`, `rename_updates_current_project`, `scene_register_dedupes_and_moves_to_front`, `scene_rename_and_forget_keep_other_lists`, `scene_operations_preserve_unknown_fields`.
- **Completion criteria**
  - `cargo fmt --check` and `cargo clippy -p workspace --all-targets --locked -- --deny warnings` exit 0.
  - `cargo test -p workspace --locked --test integration settings::` passes.
  - `cargo tree -p workspace -e features -i serde_json` output contains `preserve_order`.
  - The dependency graph check outputs `logging,types`.

### WS-8

**Title**　Project export ZIP and clone directory naming

- **Purpose**　Users need to export projects as ZIP; cloning a project needs a safe, predictable target directory name.
- **Prerequisites**　WS-2 (`is_temporary_name`), WS-4 (the method to open a target directory root and the permit model).
- **Files**　Modify `crates/workspace/src/export.rs`; create `crates/workspace/tests/export.rs`.
- **Interfaces**　Follow the WS-1 signatures; rules are in [module specification "project export"](../../architecture/modules/workspace.md#project-export) and "ZIP project publication". Key points:
  - `Workspace::export_project_archive(&self, destination: &WorkspaceRoot, file_name: &WorkspacePath, options: ExportOptions, cancel) -> Result<ExportSummary, WorkspaceError>`: return `InvalidPath` when the canonical path of the destination directory is inside the project root (including equality); default limits, which are also the maximum: 10,000 entries, 1 GiB total file bytes and 1 GiB produced ZIP, and `ExportOptions::with_limits` can only tighten them; enumerate directory by directory, rejecting names containing `\` or `:` (`InvalidPath`), symlinks (`Symlink`) and special files (`UnsupportedEntry`), and skipping `is_temporary_name`; open files with handles that do not follow links, and after opening compare the device number and object number with those at enumeration time, otherwise `Conflict`; count read bytes against the limit, returning `ArchiveLimit` when exceeded; write the ZIP as a stream into a staging file (Deflate fast level), checking cancellation and calling `ArchiveProgress` for every entry and after at least every 1 MiB read; publish after sync, returning `AlreadyExists` when the target exists and `overwrite` is false, and atomically replacing when true; on failure or cancellation clean up the staging file and leave no target; the exported file uses the default new-file permissions on Unix (`0666` minus umask).
  - `project_directory_name(display_name: &str) -> WorkspacePath`: replace `<>:"/\|?*` and control characters with `_`, trim trailing dots and spaces, truncate to 80 characters; when the result is empty or its stem (before the first `.`) is a Windows reserved device name (`CON`, `PRN`, `AUX`, `NUL`, `COM1` to `COM9`, `LPT1` to `LPT9`, case-insensitive), use `Openflow` instead; then append `-` and an 8-character lowercase hex random suffix; the return value always passes `WorkspacePath::parse`.
- **Steps**
  1. Implement `project_directory_name`: replace character by character, trim the end, truncate to 80 by character (not byte), then check for empty and reserved names, and finally append the random suffix (the first 8 hex characters of `uuid::Uuid::new_v4`).
  2. Implement export: first validate that the destination is not inside the project; open the staging file (`.openflow-<UUID>.tmp` inside the destination directory, mode `0666` minus umask); use the streaming writer of `zip`; check entry and byte counts during traversal; after the ZIP is complete, sync, then choose exclusive or overwrite publication per `overwrite`.
  3. Delete the staging file on cancellation and failure.
  4. Write the tests.
- **Caveats and pitfalls**
  - The 80 characters are counted by `char`; do not truncate in the middle of a multi-byte character.
  - A directory entry may be replaced by a link or another file between enumeration and opening: compare device and object numbers using metadata from the opened handle, and do not trust enumeration results.
  - The progress callback runs on a blocking thread and must not be called while holding internal locks.
  - Exported ZIP files are kept by the user; do not set them to `0600`.
  - The `.agent/` session directory and `assets/` inside the project are exported too, following the legacy version (the legacy version exported the whole project directory).
  - The target name (`file_name`) must be a single valid `WorkspacePath` segment.
- **Logging and i18n**　Export completion logs `info`: message `project exported`, fields `entries`, `bytes`, `archive_bytes`, `duration_ms`; failures are logged by the caller. i18n: export-related notices (progress, completion, failure) are registered by the `ui` work order; error codes such as `ArchiveLimit` and `AlreadyExists` already exist.
- **master source**　`master:apps/server/src/routes/workspaces/files/export.ts` (export: limits, rejection rules, device and inode comparison, cancellability); `master:apps/server/src/routes/workspaces/clone.ts` (directory name sanitization, reserved device names, 80 characters, random suffix, 300-second deadline). Keep: all limits and rejection rules, and the naming rules. Discard: whole-archive in-memory buffering, the HTTP response and the download file name; the 300-second deadline is implemented by `app` through a cancellation token and is not timed inside this module.
- **Closed issue**　`workspace-project-export.md`.
- **Tests**　`crates/workspace/tests/export.rs`: `exported_archive_round_trips_project_bytes`, `export_rejects_entry_count_over_limit`, `export_rejects_byte_total_over_limit`, `export_rejects_backslash_and_colon_names`, `export_rejects_symlink_and_special_files`, `export_rejects_file_replaced_after_enumeration` (use a test hook to replace the file before opening), `export_rejects_destination_inside_project`, `export_cancel_leaves_no_target`, `export_existing_target_requires_overwrite`, `export_skips_temporary_names`, `export_reports_progress`; unit tests for `project_directory_name` live in `export.rs`: `illegal_characters_become_underscores`, `trailing_dots_and_spaces_are_trimmed`, `long_names_are_truncated_by_chars`, `reserved_device_names_fall_back`, `empty_name_falls_back`, `result_always_parses_as_workspace_path`.
- **Completion criteria**
  - `cargo fmt --check` and `cargo clippy -p workspace --all-targets --locked -- --deny warnings` exit 0.
  - `cargo test -p workspace --locked --test integration export::` passes, and `cargo test -p workspace --locked --lib` passes.
  - The dependency graph check outputs `logging,types`.

### WS-9

**Title**　Verify workspace on Linux, case-sensitive APFS and power-loss simulation

- **Purpose**　Tests so far have run only on the macOS default (case-insensitive) APFS; path aliasing, exclusive publication and leases must be actually verified on other filesystems.
- **Prerequisites**　WS-1 to WS-8 merged.
- **Files**　Create `.github/workflows/workspace-platform.yml`; when tests fail, modify the corresponding `crates/workspace/src/*.rs` and `tests/*.rs`.
- **Interfaces**　No new public interfaces.
- **Steps**
  1. Create the GitHub Actions workflow: triggered on `pull_request` and `push` to `rust`; two jobs, `ubuntu-latest` and `macos-latest`; steps are `actions/checkout`, `dtolnay/rust-toolchain@stable`, and running `cargo test -p workspace --locked`. The Linux job additionally runs `cargo clippy -p workspace --all-targets --locked -- --deny warnings`.
  2. On a macOS development machine, create a case-sensitive APFS volume and run the same test suite:
     - `hdiutil create -size 1g -fs "Case-sensitive APFS" -volname OFCS "$TMPDIR/ofcs.dmg"`
     - `hdiutil attach "$TMPDIR/ofcs.dmg"`
     - `TMPDIR=/Volumes/OFCS cargo test -p workspace --locked`
     - after finishing, `hdiutil detach /Volumes/OFCS`.
  3. For each failure, judge whether the test assumed case insensitivity (change it to detect at runtime and skip, printing the reason) or the implementation is defective (fix it).
  4. Add a forced-kill test: `killed_writer_leaves_target_intact` in `crates/workspace/tests/files.rs`: start a subprocess writing a large file, `kill -9` it before publication, and assert that the target is either the old content or the complete new content, that the staging name does not appear in `list` results, and that `remove_stale_temporaries` with `Duration::ZERO` can clean it up.
  5. Record in the PR description: the filesystem used, mount options, the number of passed and skipped tests, and the Windows status (see the module specification's "open questions").
- **Caveats and pitfalls**
  - Do not hard-code `/tmp` in test paths; use `tempfile`, which honors `TMPDIR`.
  - Windows is outside this task's scope: the Windows approach (ACL and exclusive publication primitives) is decided by an owner question; do not add a `windows-latest` job, which would fail without a Windows implementation.
  - Power-loss durability cannot be simulated in CI; verify forced kill only.
- **Logging and i18n**　No logging; no i18n (tests and CI only).
- **master source**　None.
- **Closed issue**　`workspace-platform-coverage.md` (the Linux, case-sensitive APFS and forced-kill parts; the Windows part stays open and becomes a separate task after the owner question is decided).
- **Tests**　The CI jobs and the forced-kill test above.
- **Completion criteria**
  - The `ubuntu-latest` and `macos-latest` GitHub Actions jobs show as passing.
  - On the case-sensitive APFS volume, `TMPDIR=/Volumes/OFCS cargo test -p workspace --locked` exits 0.
  - `cargo fmt --check` exits 0.

### WS-10

**Title**　Generate settings and project bundle fixtures with the legacy code and rerun compatibility tests

- **Purpose**　Synthetic fixtures come from inferences about the legacy format; real bytes written by legacy code verify unknown fields, key order and ZIP boundary entries.
- **Prerequisites**　WS-5, WS-7.
- **Files**　Create `crates/workspace/tests/fixtures/legacy-settings-written.json` and `crates/workspace/tests/fixtures/legacy-project-written.zip`; modify `crates/workspace/tests/settings.rs` and `tests/archive.rs`. Generation scripts go in a temporary directory outside `/private/tmp/claude-501/s/723532236768/scratchpad/` and do not enter the repository.
- **Interfaces**　None.
- **Steps**
  1. Obtain the legacy code: `git worktree add ../Openflow-app-master-fixtures master` (next to the repository; `git worktree remove ../Openflow-app-master-fixtures` when done).
  2. In `apps/server` of the `master` worktree, install dependencies (`pnpm install --frozen-lockfile`) and write a one-off Node script: use `conf@15.1.0` (matching `master:apps/server/package.json`) to create `settings.json` with fictional values, covering: unknown top-level keys, `project`, `projectList`, `sceneList` and extra fields under `stores["openflow.projectList"]`, nested unknown values and non-ASCII keys; use `fflate@0.8.3`'s `zipSync` to produce a project ZIP containing canvas JSON, an `assets/` subdirectory, empty directory entries, non-ASCII file names and one non-canvas file larger than 20 MiB. Use fictional values such as `/example/` for all paths and content.
  3. Copy the two generated files into the repository fixture directory.
  4. Add `written_settings_round_trip_preserves_unknown_fields_and_key_order` in `tests/settings.rs`: read the fixture, `set` an unrelated key, read it back, and assert byte equivalence except for the target key (comparing the parsed ordered structure).
  5. Add `written_project_archive_unpacks_byte_for_byte` in `tests/archive.rs`: after unpacking, compare each file's content hash against the manifest recorded by the script.
  6. State the generation command, the sanitization method and the legacy fields not covered in the PR description.
- **Caveats and pitfalls**
  - Fixtures must contain no real paths, credentials or user content; all values in the script are hand-written.
  - `conf` serializes with `\t` indentation; tests do not compare indentation, only the parsed ordered structure.
  - The fixture file names differ from the legacy synthetic fixtures; keep the legacy fixtures.
  - When done, confirm that `git worktree list` no longer contains the temporary worktree.
- **Logging and i18n**　No logging; no i18n.
- **master source**　`master:apps/server/src/utils/conf/index.ts`, `master:apps/server/package.json` (`conf ^15.1.0`, `fflate ^0.8.3`), `master:apps/server/src/routes/workspaces/clone.ts`, `master:apps/server/src/routes/workspaces/files/export.ts` (the written shape of legacy ZIPs).
- **Closed issue**　`workspace-legacy-fixtures.md`.
- **Tests**　The two tests above.
- **Completion criteria**
  - `cargo test -p workspace --locked --test integration -- settings:: archive::` passes, and the output contains both new test names.
  - `git worktree list` does not contain the temporary worktree.
  - `cargo fmt --check` exits 0.

### WS-11

**Title**　Measure duration and memory for 100,000 directory entries, 1 GB range reads and paginated search

- **Purpose**　The migration plan requires measuring a baseline before setting targets; there is currently no workspace performance data at all.
- **Prerequisites**　WS-4.
- **Files**　Create `crates/workspace/tests/performance.rs`.
- **Interfaces**　No public interfaces; tests are marked `#[ignore]`.
- **Steps**
  1. In the test, use `tempfile` under `TMPDIR` to generate: a directory with 100,000 small files (`std::fs::File::create`, writing 1 byte) and a 1 GiB sparse file (`File::set_len`).
  2. Run each operation 5 times and take the median, printing `name=<operation> median_ms=<milliseconds> peak_rss_kb=<peak>`: `list` (whole directory), exact-name `read`, alias-spelling `read` (case-insensitive volumes), `read_range` reading 4 KiB (middle of the file), `list_page` paging through all 100,000 entries (`limit=50`), `list_page` with a search term, and `remove_stale_temporaries` (with 1,000 expired staging files in the directory).
  3. Use `getrusage(RUSAGE_SELF).ru_maxrss` for peak memory (`rustix::process::getrusage`; `rustix` is already a dependency; macOS reports bytes and Linux kilobytes, which the output must state).
  4. Baseline comparison: in the `master` worktree, run `fs.readdir` and the equivalent of `queryAssets` over the same directory with Node, record durations and write them into the PR description.
  5. When results exceed the migration plan thresholds ([migration plan §1.2](../MIGRATION_PLAN.md#12-metrics-measure-the-baseline-first-then-set-targets)), evaluate caching real names by parent directory identity and record the conclusion; do not implement it in this task.
- **Caveats and pitfalls**
  - `--release` is required; debug build numbers are meaningless.
  - Tests do not run in the default `cargo test`, to avoid slowing CI; trigger with `-- --ignored`.
  - Do not read the whole 1 GiB file into memory; read only the range.
  - Clean up before and after each measurement to avoid mixing in filesystem cache state; record the "warm cache" premise.
- **Logging and i18n**　No logging; no i18n.
- **master source**　`master:apps/server/src/utils/assets/index.ts` (`queryAssets`) as the comparison baseline.
- **Closed issue**　`workspace-performance.md`.
- **Tests**　`crates/workspace/tests/performance.rs`: `measure_directory_listing`, `measure_range_read_in_large_file`, `measure_alias_lookup`, `measure_paged_search`, `measure_stale_cleanup`.
- **Completion criteria**
  - `cargo test -p workspace --release --test integration performance:: -- --ignored --nocapture` exits 0 on macOS and prints five lines of `median_ms`.
  - The numbers are written into the PR description.
  - `cargo fmt --check` and `cargo clippy -p workspace --all-targets --locked -- --deny warnings` exit 0.

## canvas

### CV-1

**Title**　Make undo and redo atomic preflights and expose the content revision

- **Purpose**　When records and the document disagree (for example, history left over after an external reload), undo may apply partially and then fail, corrupting the canvas; `app` also needs to read the content revision.
- **Prerequisites**　None. Read [canvas module specification "commands and undo"](../../architecture/modules/canvas.md#commands-and-undo).
- **Files**
  - Modify `crates/canvas/src/session.rs`: `undo`, `redo`, `content_revision`, preflight.
  - Modify `crates/canvas/src/error.rs`: add `HistoryConflict` (code `canvas.history_conflict`) and `SourceChanged` (code `canvas.source_changed`). `SourceChanged` is used by CV-5; this task only declares it.
  - Modify `crates/canvas/src/contracts.rs`: re-export if needed.
  - Modify `crates/canvas/tests/session.rs`; unit tests go in the test module at the bottom of `session.rs`.
  - Modify `crates/app/src/save.rs`: `undo` on lines 20 to 21, and `redo` in the same function group, adapting to the new signatures. This is the minimal cross-crate change, because the signature change prevents `app` from compiling.
- **Interfaces**
  - `pub fn undo(&mut self) -> Result<Option<CanvasChange>, CanvasError>`, `pub fn redo(&mut self) -> Result<Option<CanvasChange>, CanvasError>`: an empty stack returns `Ok(None)`; a failed preflight returns `Err(HistoryConflict)`, with the document, both stacks and the revision unchanged.
  - `pub fn content_revision(&self) -> u64` (changed from `pub(crate)` to public).
- **Steps**
  1. Read `Edit`, `EditOperation` and `apply` in `session.rs`: undo applies the top record in reverse, and redo applies it forward.
  2. Add the private function `preflight(document: &CanvasDocument, edit: &Edit, direction) -> Result<(), CanvasError>`: check every operation in the record (the node or connection exists, list positions are valid, the field path is writable); return `HistoryConflict` if any check fails; do not modify the document.
  3. Change `undo` and `redo` to `preflight` first and only pop and apply the record when it passes; application after a passed preflight must not return an error (if the existing `apply` can fail, move all failure checks into `preflight`).
  4. Make `content_revision` public.
  5. Update `crates/app/src/save.rs`: change `Ok(session.undo())` to `session.undo().map_err(...)` mapped to `AppError` (following the file's existing `CanvasError` to `AppError` conversion; if none exists, use `?` and `From`).
  6. Write the tests.
- **Caveats and pitfalls**
  - The preflight must use the same checks as application, otherwise it could pass while application fails; do so by reusing the preflight's location results during application, or by cloning the document and applying once before the real application (not advisable for large documents); prefer reusing the location logic.
  - On a failed preflight, `content_revision`, `edit_revision` and the save marker must not change.
  - Keep the top record so the user can continue other edits; do not clear history because of a conflict (that would lose other undoable records).
  - `app`'s interface handling of `HistoryConflict` is handled by the `app`/`ui` work orders.
- **Logging and i18n**　`HistoryConflict` is handled by the caller and not logged by `canvas`; no logging. i18n: keys `error.canvas.history_conflict` and `error.canvas.source_changed` (default `en` and `zh-CN` texts are filled in by the `ui` work order; the legacy version has no corresponding keys).
- **master source**　`restore` in `master:apps/web/src/pages/workspace/panels/canvas/useCanvasHistory.ts` (the legacy snapshot-style history had no conflict concept). Keep: the 100-step undo stack and the viewport not being part of history. Change: undo and redo become record-style with preflights, because the native version uses field-level records rather than whole-image snapshots.
- **Closed issue**　`canvas-undo-atomicity.md`.
- **Tests**　Unit tests in `crates/canvas/src/session.rs`: `undo_with_inconsistent_record_returns_history_conflict_and_changes_nothing`, `redo_with_inconsistent_record_returns_history_conflict_and_changes_nothing`, `conflict_keeps_both_stacks`; `crates/canvas/tests/session.rs`: `empty_stacks_return_ok_none`, `content_revision_is_public_and_ignores_viewport`. These tests go in the `#[cfg(test)]` module at the bottom of `session.rs` (which can access private stacks): to build an inconsistent record, push an `Edit` that removes a nonexistent node directly onto the undo stack, or delete the node corresponding to the top record from `session.document` and then undo. `crates/canvas/tests/session.rs` keeps only the two public-interface tests `empty_stacks_return_ok_none` and `content_revision_is_public_and_ignores_viewport`.
- **Completion criteria**
  - `cargo fmt --check` and `cargo clippy -p canvas --all-targets --locked -- --deny warnings` exit 0.
  - `cargo test -p canvas --locked` and `cargo test -p app --locked` pass.
  - The dependency graph check outputs `logging,types`.

### CV-2

**Title**　Enable float_roundtrip and fix number writing per the specification table

- **Purpose**　Legacy canvas numbers must match the values JavaScript reads after editing; the default `serde_json` decimal parsing may be off by one digit, and overflow literals must be rejected.
- **Prerequisites**　None. Read [canvas module specification "number representation"](../../architecture/modules/canvas.md#number-representation).
- **Files**　Modify `crates/canvas/Cargo.toml`, the root `Cargo.lock`; create `crates/canvas/tests/number_forms.rs`, `crates/canvas/tests/fixtures/number-forms.json`.
- **Interfaces**　No public interface changes.
- **Steps**
  1. In `crates/canvas/Cargo.toml`, change the `serde_json` features to `["preserve_order", "float_roundtrip"]`; do not enable `arbitrary_precision`.
  2. Run `cargo build --workspace` (without `--locked`) to update the lock file, and review that the diff contains only feature changes.
  3. Generate JavaScript reference values: in a temporary directory outside the repository, run `node -e` to output `JSON.stringify(JSON.parse(literal))` for each literal, and record the results. Literals: `9007199254740993`, `18446744073709551615`, `18446744073709551616`, `123456789012345678901234567890`, `0.1`, `1.7976931348623157e308`, `0.30000000000000004`, `1E2`, `2.5e-3`, `-0`, `-0.0`, `1e-400`.
  4. Write these literals as node `data` field values of a canvas into `number-forms.json`.
  5. Write the test: parse → edit an unrelated field (`rename` a node) → `to_bytes` → re-parse the output with `serde_json`, and assert per field according to the specification table: integers within `i64`/`u64` stay integers; integers beyond are parsed as `f64` and written in the shortest round-trip form; decimals round-trip equal; `-0` is written as `-0.0`; `1e-400` becomes `0.0`.
  6. Test `1e400` separately: construct canvas bytes containing `1e400`, and `CanvasDocument::parse` returns `CanvasError::Json`.
  7. When unedited, `to_bytes` returns the original bytes.
- **Caveats and pitfalls**
  - The `serde_json` feature takes effect uniformly across the whole cargo workspace; `float_roundtrip` only changes parsing precision and speed, not serialization, but run `cargo test --workspace --locked` to confirm no regressions.
  - Do not enable `arbitrary_precision`: it makes `serde_json::to_value` turn integers into private number objects, breaking the parameters of `types::AppError`.
  - `-0` is written as `-0.0` rather than `-0`: that is `serde_json`'s output for `F64(-0.0)`, and JavaScript reads it as the same negative zero.
  - Assertion values must come from Node's reference output; do not write them from memory.
- **Logging and i18n**　No logging; no i18n.
- **master source**　`master:apps/web/src/pages/workspace/canvasFile.ts` (the legacy version wrote files with `JSON.stringify`, writing non-finite numbers as `null`). Keep: values read by JavaScript as the compatibility baseline.
- **Closed issue**　`canvas-legacy-number-precision.md`.
- **Tests**　`crates/canvas/tests/number_forms.rs`: `integers_within_u64_stay_integers`, `integers_beyond_u64_round_like_javascript`, `decimals_round_trip_like_javascript`, `negative_zero_is_written_as_negative_zero`, `underflow_becomes_zero`, `overflow_literal_fails_to_open`, `unedited_document_returns_original_bytes_with_odd_numbers`.
- **Completion criteria**
  - `cargo fmt --check` and `cargo clippy -p canvas --all-targets --locked -- --deny warnings` exit 0.
  - `cargo test -p canvas --locked --test number_forms` reports 7 tests passing.
  - `cargo test --workspace --locked` passes.
  - The dependency graph check outputs `logging,types`.

### CV-3

**Title**　FinishGroupDrag reorders the node list after a reparent and MergeGroups fixes its position

- **Purpose**　The legacy version relies on the flat array's "parent before child, depth first" order; not reordering would change drawing layers and serialization order.
- **Prerequisites**　CV-1 (also modifies `session.rs`). Read [canvas module specification "commands and undo"](../../architecture/modules/canvas.md#commands-and-undo).
- **Files**　Modify `crates/canvas/src/session.rs`, `crates/canvas/tests/session.rs`, `crates/canvas/tests/structure.rs`.
- **Interfaces**　No public signature changes; behavior changes for `FinishGroupDrag` and `MergeGroups`.
- **Steps**
  1. Read `finishGroupDrag`, `getSelectionTree` and `mergeGroups` in `master:apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts` and `selectionNodes.ts`.
  2. In the `FinishGroupDrag` planning in `session.rs`: if at least one node changed parent, compute the reordered sequence: top-level nodes keep their original relative order, and each node is immediately followed by its descendants (depth first, with siblings keeping their original relative order); express "from the original order to the new order" as list operations in the same `Edit` (following the existing approach of generating list operations in document order within a batch).
  3. When no parent changed, generate no reordering operations.
  4. In `MergeGroups` planning, insert the merged group before its first child node; when it has no children, place it at the end of the list.
  5. Undo must restore the original list order.
  6. Write the tests.
- **Caveats and pitfalls**
  - Reordering must be part of the same history record as the reparenting and snapping, otherwise undo takes two steps.
  - The relative order of uninvolved nodes stays unchanged.
  - List operation indices are corrected against the current list at application time (existing mechanism); do not store original indices.
  - Do not implement "depth first" as sorting by ID.
- **Logging and i18n**　No logging; no i18n.
- **master source**　`master:apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts` (`finishGroupDrag`), `master:apps/web/src/pages/workspace/panels/canvas/selectionNodes.ts` (`getSelectionTree`, `groupNodes`, `mergeGroups`). Keep: reordering results matching the legacy version.
- **Closed issue**　`canvas-group-order.md`.
- **Tests**　`crates/canvas/tests/session.rs`: `finish_group_drag_reorders_parent_before_children`, `finish_group_drag_without_reparent_keeps_order`, `finish_group_drag_reorder_is_one_undo_step`, `finish_group_drag_cross_group_reorders`, `finish_group_drag_leave_group_reorders`; `crates/canvas/tests/structure.rs`: `merge_groups_inserts_before_first_child`, `merge_groups_without_children_appends`. The expected order of each test is derived by hand from the same input in `master` and written into the test assertions.
- **Completion criteria**
  - `cargo fmt --check` and `cargo clippy -p canvas --all-targets --locked -- --deny warnings` exit 0.
  - `cargo test -p canvas --locked --test session --test structure` passes.
  - The dependency graph check outputs `logging,types`.

### CV-4

**Title**　Switch the clipboard to data patches and reference keys

- **Purpose**　Legacy node copy hooks return data patches covering text, Previz and frame analysis; the current code has only text snapshots, and the cross-project reference check hard-codes the text key.
- **Prerequisites**　CV-1. Read [canvas module specification "clipboard"](../../architecture/modules/canvas.md#clipboard).
- **Files**　Modify `crates/canvas/src/clipboard.rs`, `crates/canvas/tests/clipboard.rs`, and the places in `crates/app/src/` that call `ClipboardPayload::copy` and `has_workspace_references` (first run `grep -rn "ClipboardPayload::copy\|has_workspace_references" crates/app/src`; if there are no call sites, do not change it).
- **Interfaces**
  - `ClipboardPayload::copy(..., data_patches: &HashMap<NodeId, serde_json::Map<String, serde_json::Value>>) -> Result<Self, CanvasError>`: replaces the former `text_snapshots: &HashMap<NodeId, String>`; patches are objects shallow-merged into the `data` of that node's copy, with keys whose value is `null` removed from the copy; if a patch targets a node outside the selection tree, return `ClipboardInvalid`.
  - `has_workspace_references(&self, reference_keys: &[&str]) -> bool`: returns true when the copy contains relative media output, or when the `data` of any node contains the listed keys with a non-empty string value; keys removed by a patch no longer count.
- **Steps**
  1. Read the existing `copy` handling of `text_snapshots` in `clipboard.rs` (writing `textSnapshot` and deleting `textPath`).
  2. Replace it with generic patch merging: for each node with a patch, write key by key, deleting on `null`.
  3. Validate that patch targets belong to the selection tree (including descendants), otherwise `ClipboardInvalid`.
  4. Change `has_workspace_references` to the parameterized version; other logic (the relative media output check keeps using `isNodeOutput` and non-protocol, non-`//` URLs) is unchanged.
  5. Update call sites and tests.
- **Caveats and pitfalls**
  - `null` in a patch means "delete this key", corresponding to `undefined` returned by legacy hooks; do not write `null` into the copy.
  - Key names are defined by the nodes themselves and not interpreted by `canvas`; do not hard-code `textSnapshot`, `trumanMapSnapshot` or `frameAnalysis` in `canvas`.
  - Shallow merging covers only top-level keys, not recursively.
  - This signature change is breaking, and all call sites must be updated in the same change.
- **Logging and i18n**　No logging; no i18n (`ClipboardInvalid` already exists).
- **master source**　The legacy canvas clipboard implementation, node scaffold event, text node and scene node sources on `master`. Keep: the patch shapes and deletion semantics of the three node types. Discard: the Vue event system.
- **Closed issue**　`canvas-clipboard-data-patches.md`; together with the copy hook part of `canvas-app-ui-integration.md`.
- **Tests**　`crates/canvas/tests/clipboard.rs`: `text_patch_sets_snapshot_and_removes_path`, `previz_patch_sets_snapshot_and_removes_path`, `frame_analysis_patch_sets_value`, `null_patch_value_removes_key`, `patch_for_node_outside_selection_is_rejected`, `reference_keys_block_cross_project_paste`, `removed_reference_key_is_not_counted`.
- **Completion criteria**
  - `cargo fmt --check` and `cargo clippy -p canvas --all-targets --locked -- --deny warnings` exit 0.
  - `cargo test -p canvas --locked --test clipboard` passes, and `cargo test -p app --locked` passes.
  - The dependency graph check outputs `logging,types`.

### CV-5

**Title**　Add DuplicateNodes, PatchNodeData and SetNodeStyle commands

- **Purpose**　Creating copies, partially updating node data and setting group colors must each be a single undoable command, and drag-copying must be commit-able in the same batch as `FinishGroupDrag`.
- **Prerequisites**　CV-1 (`SourceChanged`, `content_revision`), CV-3 (also modifies `session.rs`, and the `FinishGroupDrag` reordering is in place).
- **Files**　Modify `crates/canvas/src/session.rs`, `crates/canvas/src/contracts.rs`, `crates/canvas/tests/session.rs`.
- **Interfaces**　Rules are in [module specification "commands and undo"](../../architecture/modules/canvas.md#commands-and-undo); signatures follow the "Contracts" code block of the module specification:
  - `CanvasCommand::DuplicateNodes { ids, copy_ids, data_patches, measured, copy_incoming_edges, label_suffix, fallback_label, expected_content_revision }`
  - `CanvasCommand::PatchNodeData { id, set, remove }`
  - `CanvasCommand::SetNodeStyle { styles: Vec<(NodeId, NodeStyle)> }`
  - `NodeStyle` (`#[non_exhaustive]`, `new`, `with_group_color`, `with_group_opacity`)
- **Steps**
  1. Read `duplicateNodes` and `startDragCopy` in `master:apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts`, and `changeGroupColor` and `getSelectionTree` in `selectionNodes.ts`.
  2. Add `NodeStyle`: `with_group_color` accepts only `#` plus six hex digits, and `with_group_opacity` only 0 to 100, otherwise `InvalidCommand`; at least one must be set.
  3. Implement `PatchNodeData`: `set` keys are written or replaced, `remove` keys are deleted, and a key appearing in both returns `InvalidCommand`; create the object when the node's `data` is missing, and return `InvalidCommand` when it is not an object; changes involving `label` enter structural history, consistent with `UpdateNodeData`, while other keys do not.
  4. Implement `SetNodeStyle`: modify `style["--groupColor"]` and `style["--groupOpacity"]` (in `25%` form) only for `canvasGroup` nodes, preserving other style keys; non-group nodes return `InvalidCommand`; undoable.
  5. Implement `DuplicateNodes`: first compare `expected_content_revision` with the current content revision, returning `SourceChanged` when different without producing changes; validate that `copy_ids` correspond one-to-one with selection tree nodes, that new IDs are valid and do not duplicate existing IDs or one another (`InvalidCommand`), that `measured` covers all selection tree nodes (`MissingDimensions`), and that `data_patches` keys belong to the selection tree (`InvalidCommand`); each copy's `data` is first shallow-merged with patches (`null` deletes), then `mediaTask` is cleared, references in `referenceOrder` and `promptModel` are remapped, and runtime state fields are cleared per the clipboard rules; the roots of the selection are shifted right within the parent coordinate system by "selection tree bounding box width + 64", with descendants keeping their relative positions; copies keep the original node's parent; `data.label` is the original name (or `fallback_label` when missing or empty) plus `label_suffix`; when `copy_incoming_edges` is true, copy connections whose target is in the selection tree (sources inside the tree are redirected to copies, sources outside the tree but existing keep the original source, and new connection IDs are generated), and when false, copy no connections.
  6. Confirm that a `FinishGroupDrag` after `DuplicateNodes` in the same `Batch` can reference the new IDs in `copy_ids`, making the whole batch one history step.
  7. Write the tests.
- **Caveats and pitfalls**
  - Copy IDs are supplied by the caller rather than generated internally, so subsequent commands in the same batch can reference them.
  - The bounding box width comes from `measured` and node positions, not the node's original width field.
  - When `copy_incoming_edges` is false, connections inside the selection are not copied either (consistent with the legacy version).
  - The offset is within the parent coordinate system; do not convert it to absolute canvas coordinates.
  - New command variants and types are incremental changes (`CanvasCommand` is `#[non_exhaustive]`); for the impact on `app`/`node-graph`/`ui` see the module specification's "requirements for other modules"; this task does not modify their documents.
- **Logging and i18n**　No logging; i18n: the `SourceChanged` key is already registered by CV-1.
- **master source**　`master:apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts` (`duplicateNodes`, `startDragCopy`), `master:apps/web/src/pages/workspace/panels/canvas/selectionNodes.ts` (`changeGroupColor`). Keep: the offset formula (bounding box width plus 64), copies keeping the parent, the label suffix and the incoming edge rules.
- **Closed issue**　`canvas-missing-commands.md`.
- **Tests**　`crates/canvas/tests/session.rs`: `duplicate_offsets_roots_by_bounds_plus_sixty_four`, `duplicate_uses_caller_supplied_ids`, `duplicate_appends_label_suffix_with_fallback`, `duplicate_copies_internal_and_external_incoming_edges_when_requested`, `duplicate_copies_no_edges_when_not_requested`, `duplicate_merges_patches_and_removes_null_keys`, `duplicate_with_stale_content_revision_returns_source_changed`, `duplicate_rejects_duplicate_ids`, `duplicate_then_finish_group_drag_is_one_undo_step`, `patch_node_data_changes_only_listed_keys`, `patch_node_data_rejects_overlapping_keys`, `set_node_style_changes_only_group_style_keys`, `set_node_style_rejects_non_group`, `set_node_style_is_undoable`.
- **Completion criteria**
  - `cargo fmt --check` and `cargo clippy -p canvas --all-targets --locked -- --deny warnings` exit 0.
  - `cargo test -p canvas --locked --test session` passes.
  - The dependency graph check outputs `logging,types`.

### CV-6

**Title**　Implement document snapshots with shared ownership and provide shared_document

- **Purpose**　`app` deep-copies the whole document to refresh views and save, with cost growing linearly with node count and happening inside the state lock.
- **Prerequisites**　CV-5 (to avoid conflicts with new commands' `session.rs` changes), CV-4 (also modifies `clipboard.rs`). Read [module specification "shared snapshots"](../../architecture/modules/canvas.md#shared-snapshot).
- **Files**　Modify `crates/canvas/src/document.rs`, `session.rs`, `query.rs`, `structure.rs`, `clipboard.rs`, `tests/document.rs`, `tests/session.rs`.
- **Interfaces**
  - `CanvasSession::shared_document(&self) -> std::sync::Arc<CanvasDocument>`: O(1), returning a shared snapshot of the current document; snapshots already handed out never change.
  - The node and connection fields of `CanvasDocument` use shared ownership (`Arc`), so cloning copies only pointers and indices; original bytes are `Arc<[u8]>`.
  - The session holds `Arc<CanvasDocument>` internally, and changes go through `Arc::make_mut`.
- **Steps**
  1. Read `original_bytes: Option<Vec<u8>>` and the node and connection containers in `document.rs`; list every place that reads or modifies them.
  2. Change `original_bytes` to `Option<Arc<[u8]>>`; change node and connection storage to `Arc<Node>` and `Arc<Connection>` (or an equivalent shared container), using `Arc::make_mut` at modification sites to copy the changed node.
  3. The session holds `Arc<CanvasDocument>`; all mutable entry points go through `Arc::make_mut`. While a snapshot is alive, the first edit copies the document shell (pointer level), copying only changed nodes or connections.
  4. Add `shared_document`; keep `document()` (returning a reference) to avoid breaking callers.
  5. Ensure `to_bytes` still returns the original bytes for an unedited document (the content of `Arc<[u8]>`).
  6. Update tests and add snapshot semantics tests.
- **Caveats and pitfalls**
  - Do not wrap each node's internal JSON value in another `Arc`; the sharing granularity is nodes and connections.
  - `Arc::make_mut` copies only when the reference count is greater than 1; edits while a snapshot is alive must not copy unchanged nodes.
  - Serialization order and `preserve_order` behavior must not change.
  - `app` switching to `shared_document` belongs to the `app` work order; this task does not modify `app`.
  - Use `Arc::ptr_eq` for pointer equality assertions.
- **Logging and i18n**　No logging; no i18n.
- **master source**　None (a performance design; the legacy version used browser in-memory objects).
- **Closed issue**　`canvas-snapshot-sharing.md`.
- **Tests**　`crates/canvas/tests/document.rs`: `clone_shares_node_storage`, `unedited_bytes_are_shared_not_copied`; `crates/canvas/tests/session.rs`: `snapshot_is_unchanged_by_later_edits`, `snapshot_is_unchanged_by_undo`, `edit_with_live_snapshot_copies_only_touched_node` (compare unchanged nodes with `Arc::ptr_eq`), `shared_document_is_constant_time_shape` (with 5,000 nodes the call clones no nodes: assert that node `Arc` strong counts do not increase after the call).
- **Completion criteria**
  - `cargo fmt --check` and `cargo clippy -p canvas --all-targets --locked -- --deny warnings` exit 0.
  - `cargo test -p canvas --locked` passes (all existing tests keep passing).
  - The dependency graph check outputs `logging,types`.

### CV-7

**Title**　Layout geometry verification for multi-row, multi-component and tall nodes

- **Purpose**　Existing layout tests cover only small single-row graphs; the specification requires acceptance by hierarchy, gap floors and no overlap.
- **Prerequisites**　CV-3 (verify after the layout and group command behavior in `session.rs` is stable).
- **Files**　Modify `crates/canvas/tests/layout.rs`; create `crates/canvas/tests/fixtures/layout-multirow.json`; if tests expose defects, modify `crates/canvas/src/layout.rs`.
- **Interfaces**　None.
- **Steps**
  1. Create the fixture: at least 3 disconnected components, one of which has 4 layers with 2 to 3 nodes per layer; node heights ranging from 80 to 600; include one group and its child nodes. Node sizes are written into the fixture.
  2. Add tests in `tests/layout.rs`: run whole-graph layout and assert: all node rectangles are pairwise non-overlapping; the gap between adjacent nodes in the same rank is at least `nodeGap`; the gap between ranks is at least `rankGap`; the bounding boxes of components do not intersect; nodes in the same rank are top-aligned (`rankalign: top`).
  3. Generate the legacy Dagre reference: in a temporary directory outside the repository run `npm init -y && npm install @dagrejs/dagre@3.1.1`, write a Node script that reads the same fixture and runs layout with the parameters of `master:apps/web/src/pages/workspace/panels/canvas/arrangeCanvas.ts` (`rankdir: "LR"`, `rankalign: "top"`, `nodesep`, `ranksep`, `edgesep: 32`; read the values of `nodeGap` and `rankGap` from that file), printing each node's rank and order.
  4. In the tests, assert that the rank assignment of the Rust layout matches the reference (comparing only levels and relative order within a level, not coordinates); write differences into the PR description.
  5. Run on a local macOS machine; for Linux, beyond the CI established by WS-9, when canvas needs similar CI, request an additional canvas CI job in the PR description of CV-9 (this task does not modify `.github/`, to avoid conflicts with WS-9).
- **Caveats and pitfalls**
  - `rust-sugiyama` has only a uniform `vertex_spacing` and cannot express the legacy `nodesep`, `ranksep` and `edgesep` separately; tests assert "not less than" rather than comparing exact gaps.
  - Do not compare point-by-point coordinates; layout libraries differ, and coordinates are allowed to vary.
  - Node scripts and `node_modules` do not enter the repository.
  - If the legacy graph constraints cannot be met, record it in the same change, evaluate porting Dagre, and update the module specification's "open questions" (this task does not modify the module document).
- **Logging and i18n**　No logging; no i18n.
- **master source**　`master:apps/web/src/pages/workspace/panels/canvas/arrangeCanvas.ts`, `master:apps/web/src/pages/workspace/panels/canvas/arrangeSelection.ts`, `master:apps/web/package.json` (`@dagrejs/dagre ^3.1.1`). Keep: geometry rules. Discard: exact coordinates.
- **Closed issue**　`canvas-layout-verification.md` (macOS part; Windows and Linux need corresponding CI).
- **Tests**　`crates/canvas/tests/layout.rs`: `multirow_layout_has_no_overlaps`, `multirow_layout_respects_gap_floors`, `components_do_not_cross`, `tall_nodes_are_top_aligned_per_rank`, `rank_assignment_matches_dagre_reference`.
- **Completion criteria**
  - `cargo fmt --check` and `cargo clippy -p canvas --all-targets --locked -- --deny warnings` exit 0.
  - `cargo test -p canvas --locked --test integration layout::` passes on macOS, and the output contains the five test names above.
  - The PR description lists rank differences between the Dagre reference and the Rust layout.

### CV-8

**Title**　Generate canvas fixtures with the legacy code and rerun compatibility and query tests

- **Purpose**　Synthetic fixtures do not cover the field shapes of real legacy projects; canvases written by legacy code verify round-trips, unknown fields and query fields.
- **Prerequisites**　CV-2.
- **Files**　Create `crates/canvas/tests/fixtures/legacy-canvas-written.json` and `legacy-layout-reference.json`; modify `crates/canvas/tests/document.rs` and `tests/query.rs`.
- **Interfaces**　None.
- **Steps**
  1. If the project owner supplies a sanitized legacy canvas, put it in the fixture directory and skip to step 4; otherwise: `git worktree add ../Openflow-app-master-canvas master`.
  2. Read the writing paths of `master:apps/web/src/pages/workspace/canvasFile.ts` and `canvasFiles.ts`; write a one-off Node script that constructs, with fictional content, a canvas containing groups, ports, `referenceOrder`, `promptModel`, `mediaTask`, legacy-style connection IDs and nested unknown values, and writes it through the same serialization path as the legacy version (`JSON.stringify`, with indentation matching the legacy version).
  3. Call `getCanvas`, `findCanvasNodes`, `getCanvasNodes` and `getCanvasEdges` of `master:apps/web/src/pages/workspace/panels/canvas/canvasQueries.ts` with the same content, outputting to `legacy-layout-reference.json` or a side snapshot file; when done, `git worktree remove ../Openflow-app-master-canvas`.
  4. In `tests/document.rs`, rerun `legacy_canvas_round_trips`, `legacy_edge_identifiers_round_trip` and `unedited_document_returns_original_bytes` (the version for the new fixture); in `tests/query.rs`, compare the query output fields against the legacy version and record differences item by item.
  5. State the sample source, sanitization method and differences from legacy responses in the PR description.
- **Caveats and pitfalls**
  - Fixture content is entirely hand-written fiction and contains no real paths, credentials or user content.
  - Keep legacy fixtures; new fixtures use new file names.
  - Query differences are expected (such as pagination cursor forms); record them rather than smoothing them over, unless a difference violates the module specification.
  - When done, confirm that `git worktree list` does not contain the temporary worktree.
- **Logging and i18n**　No logging; no i18n.
- **master source**　`master:apps/web/src/pages/workspace/canvasFile.ts`, `canvasFiles.ts`, `master:apps/web/src/pages/workspace/panels/canvas/canvasQueries.ts`.
- **Closed issue**　`canvas-legacy-fixtures.md`.
- **Tests**　The three round-trip tests on the new fixture plus `query_fields_match_legacy_reference`.
- **Completion criteria**
  - `cargo test -p canvas --locked --test document --test query` passes, and the output contains the test names above.
  - `git worktree list` does not contain the temporary worktree.
  - `cargo fmt --check` exits 0.

### CV-9

**Title**　Measure parse, edit and snapshot durations for 2k and 5k node canvases

- **Purpose**　The migration plan requires a baseline; after shared snapshots, the cost needs to be demonstrated.
- **Prerequisites**　CV-6.
- **Files**　Create `crates/canvas/tests/performance.rs`.
- **Interfaces**　None; tests are marked `#[ignore]`.
- **Steps**
  1. In the test, programmatically generate canvas JSON with 2,000 and 5,000 nodes (each node with about 2 KiB of `data`, one connection every 5 nodes).
  2. For each scale, run 5 times and take the median, printing `name=<operation> nodes=<n> median_ms=<milliseconds>`: `parse`, `move_one_node`, `move_one_hundred_nodes`, `undo_then_redo`, `to_bytes`, `shared_document`, `edit_with_live_snapshot`.
  3. Use `ru_maxrss` of `rustix::process::getrusage` for peak memory (if `rustix` is not in the `canvas` manifest, use external measurement with `/usr/bin/time -l cargo test ...` and write it into the PR description, without adding a dependency).
  4. Compare against the legacy baseline: in the `master` worktree, use Node to `JSON.parse` and `JSON.stringify` the same JSON, record durations and write them into the PR description.
  5. When the migration plan thresholds are exceeded, optimize and re-measure in the same fix.
- **Caveats and pitfalls**
  - `--release` is required.
  - Not run in the default `cargo test`; use `-- --ignored`.
  - Record the device model, system version and Rust version.
  - `shared_document` should be independent of node count; if it grows with scale, CV-6 has a deep-copy defect.
- **Logging and i18n**　No logging; no i18n.
- **master source**　No item-by-item source; the baseline uses `JSON.parse`/`JSON.stringify` for comparison.
- **Closed issue**　`canvas-performance.md`.
- **Tests**　`crates/canvas/tests/performance.rs`: `measure_parse_and_serialize`, `measure_moves_and_history`, `measure_shared_snapshot`.
- **Completion criteria**
  - `cargo test -p canvas --release --test integration performance:: -- --ignored --nocapture` exits 0 on macOS and prints seven `median_ms` lines per scale.
  - The numbers are written into the PR description.
  - `cargo fmt --check` and `cargo clippy -p canvas --all-targets --locked -- --deny warnings` exit 0.

## providers

### PRV-1

**Contract layer: types for recovery, requests, file caching and read-only retries**

- **Purpose**: Fix the types and ports shared by all subsequent tasks first, so PRV-2 to PRV-5 can be implemented in parallel in different files. Without them, recovery semantics, downloads, text uploads and adapters cannot compile independently.
- **Prerequisites**: None. Read [recovery](../../architecture/modules/providers.md#recovery), [contracts](../../architecture/modules/providers.md#contracts) and [events and errors](../../architecture/modules/providers.md#events-and-errors) of the [providers module specification](../../architecture/modules/providers.md).
- **Files**:
  - Modify `crates/providers/src/contracts.rs`: types and traits.
  - Modify `crates/providers/src/providers.rs`: add `mod readonly;`.
  - Create `crates/providers/src/readonly.rs`: read-only retry helper.
  - Modify `crates/providers/src/media.rs`, `template.rs`, `builtin.rs`, `text.rs` and `crates/providers/tests/*.rs`: change only call sites that fail to compile due to signature changes, without changing behavior.
- **Interfaces**:
  - `ProviderTaskData.remote_id: Option<String>`.
  - `MediaProviderPlugin::legacy_task_data(&self, &Map<String, Value>) -> Option<ProviderTaskData>`, defaulting to `None`.
  - `ProviderRegistry::register_plugin(&mut self, config: MediaProviderConfig, plugin: Arc<dyn MediaProviderPlugin>)`; delete the original `register_plugin` without configuration, rename the original `register_plugin_with_config` to `register_plugin`; `connection_revision` takes `config.connection_revision` and no longer equals `adapter_identity`.
  - `VideoMode { Named(String), References(Vec<ReferenceMode>) }`, `ReferenceMode { media_type, count }`, `ReferenceSlot { Media { media_type, index }, FirstFrame, LastFrame, Text }`; `VideoRequest.mode: Option<VideoMode>`, `VideoRequest.reference_order: Vec<ReferenceSlot>`.
  - `MessageBlock::Video { input }`, `MessageBlock::Document { input }` and the constructors `video`, `document`.
  - `ProviderError::RequestTooLarge` gains `budget: RequestBudget` (`Request`, `Images`, `Upload`, `Upstream`) and `image_index: Option<usize>`, and `size` becomes `Option<u64>`; stable codes are unchanged.
  - `FileCache`, `FileCacheKey`, `CachedFile`, `TextClient::with_file_cache`, `TextRequestLimits`, `TextRequestLimits::node_generation()`, `TextRequest::validate_limits` (declarations and defaults only; implementation is left to PRV-3).
  - `readonly::retry<T>(deadline: Duration, cancel: &CancellationToken, operation: impl FnMut() -> BoxFuture<Result<T, ProviderError>>) -> Result<T, ProviderError>`: retries at most twice, with backoff starting at 500 milliseconds and doubling, the larger of a 429's `retry_after_seconds` and the backoff, and a wait exceeding the remaining deadline not happening while the most recent error is returned.
  - Progress code constants `providers.submitting`, `providers.downloading`, `providers.checkpoint_unsaved`.
- **Steps**:
  1. In `contracts.rs`, modify types per the list above, adding `#[non_exhaustive]` and constructors to all new structs and enums.
  2. Create `readonly.rs`, implementing `retry` and `DEFAULT_*` deadline constants (30 seconds for model lists, 8 seconds for price, 20 seconds for balance).
  3. Fix compilation: use `Option` where `remote_id` is read and written, add `MediaProviderConfig` at `register_plugin` call sites, and add the new fields at `RequestTooLarge` construction sites (`budget` per existing semantics).
  4. Cover in `contracts.rs` unit tests: serde round-trips of new types (missing `remote_id`, both `VideoMode` forms), the stable code of `ProviderError::RequestTooLarge` and its `AppError` parameters.
  5. Cover in `readonly.rs` unit tests with `tokio::time::pause`: one success, success after two failures, deadline exhaustion, cancellation, and `Retry-After` exceeding the remaining deadline.
- **Caveats and pitfalls**:
  - Behavior changes are left to PRV-2 to PRV-5; this task only makes types available.
  - Serialized field names stay camelCase for compatibility with legacy checkpoints, and a missing `remote_id` must not be treated as an error.
  - The `register_plugin` rename is a breaking change; if `crates/app` already calls it, the app task must sync; this task does not modify `crates/app` and only lists affected call sites in the PR description.
- **Tests**: The unit tests above; the existing `tests/media_recovery.rs`, `media_adapters.rs`, `text_protocols.rs` and `text_config.rs` all still pass after signature-only changes.
- **Logging**: `readonly::retry` logs each retry at `debug` (fields `attempt`, `wait_ms`, `error.code`), without URLs or bodies.
- **i18n**: For the new `RequestTooLarge` parameters `budget`, `limit`, `size` and `image_index`, and the progress codes `providers.checkpoint_unsaved`, `providers.submitting` and `providers.downloading`, `ui` adds the corresponding keys.
- **master source**: `apps/server/src/utils/media/schemas.ts`, `utils/ai/files.ts`, `utils/ai/models.ts`, `utils/media/billing.ts`, `packages/providers/types.d.ts`.
- **Completion criteria**: The common commands (providers) all exit 0; `cargo test -p providers --locked --lib` reports the new contracts and readonly cases passing; `rg "register_plugin_with_config" crates/providers` has no output.
- **Closed issue**: `providers-plugin-config-binding` (contract part), `providers-read-only-retries` (helper part), `providers-recovery-semantics` (contract part), `providers-request-coverage` (contract part), `providers-files-upload` (contract part).

### PRV-2

**Recovery state machine and download rules**

- **Purpose**: Make `MediaClient` recovery, save failures, downloads and refreshes match the specification, avoiding duplicate payment and loss of already produced results.
- **Prerequisites**: PRV-1.
- **Files**: Modify `crates/providers/src/media.rs`; modify `crates/providers/tests/media_recovery.rs`; create `crates/providers/tests/media_download.rs`.
- **Interfaces**:
  - No new public signatures; behavior follows the specification's [download](../../architecture/modules/providers.md#download) and [recovery](../../architecture/modules/providers.md#recovery).
  - Internal: `download_asset(client, task_id, asset, timeouts, cancel)`, `refresh_assets` (through the adapter recovery port), `detect_mime(bytes, hint)`, the `MEDIA_EXTENSIONS` whitelist.
- **Steps**:
  1. `resume`: check `provider_id`; when `adapter_identity` or `connection_revision` differ, no longer return `InvalidConfig`, instead log `debug` and continue; an empty `adapter_identity` skips the comparison; `Prepared` with no remote ID and no assets returns `ResultUnknown`, not `NotSubmitted`.
  2. Save failures follow the specification table uniformly: a `Prepared` save failure returns `NotSubmitted`; an `Accepted` save failure keeps the remote ID in memory, does not call `cancel`, emits the progress code `providers.checkpoint_unsaved` and continues polling; a save failure for a synchronous result or `ResultsAvailable` returns `ResultUnknown` without downloading.
  3. Emit the `providers.submitting` progress before submission and `providers.downloading` before download.
  4. When the asset list contains both URLs and bytes, write `assets` only when all are URLs; otherwise write only `asset_count`.
  5. Download: change the shared `reqwest` client to a custom redirect policy (at most 5, targets must be HTTPS or loopback HTTP, no user information, reject private/link-local/loopback targets unless the initial address itself is loopback, remove authentication headers after a cross-host hop); the whole download is limited by `MediaTimeouts.download`; abort when the cumulative total exceeds 100 MiB; detect MIME by magic bytes, and the type must belong to the requested media type and be in the whitelist, otherwise `BadResponse`.
  6. 401/403/404/410: when `provider_data` exists, refresh once through the adapter recovery port and replace by original index, aborting if the count changes after the refresh; without a remote ID return `ResultUnknown`; other download failures return `ResultUnknown` after retries are exhausted while staying at `ResultsAvailable`.
  7. Legacy checkpoints: when `provider_data` is missing but the legacy `providerData` exists in `extra`, call `legacy_task_data`.
  8. Synchronously update the cases in `tests/media_recovery.rs` that contradict the old behavior, and add new cases.
- **Caveats and pitfalls**:
  - Downloads must not forward provider authentication headers across hosts; the custom redirect policy must re-check on every hop, not only the final address.
  - Refresh happens only once; a second failure within the same task goes straight to `ResultUnknown`.
  - All `wiremock` services listen only on loopback; private-target rejection tests call the decision function directly in unit tests instead of accessing real private addresses.
  - Do not write signed URLs into logs or error text.
- **Tests**:
  - `media_recovery.rs`: `resume` of `Prepared` with no remote ID; identity changes and empty identities still recover with zero submission calls; the three save failures; results mixed with bytes do not write `assets`; `files` are not overwritten (use an in-memory sink to implement merge semantics); the `legacy_task_data` path.
  - `media_download.rs`: successful redirects, no authentication across hosts, more than 5 redirects, redirects to private addresses rejected, download deadline timeouts, disguised MIME, more than 100 MiB, MIME outside the whitelist, successful refresh after expiry, count changes after refresh, `ResultUnknown` without a remote ID, progress code order.
- **Logging**: Record submission, polling, download, refresh and terminal states inside the `task_id` span; `checkpoint_unsaved` and `ResultUnknown` are logged at `warn`; do not record URLs, prompts or bodies; errors are logged once, here, where they are handled.
- **i18n**: Follow the `providers.*` stable codes; see PRV-1 for new progress code keys.
- **master source**: `apps/server/src/utils/media/generation.ts` (`downloadAsset`, `assetBytes`, `resumableAssets`), `utils/media/priceReference.ts` (`detectMimeType`), `utils/media/tasks.ts`.
- **Completion criteria**: The common commands (providers) exit 0; `cargo test -p providers --locked --test integration -- media_recovery:: media_download::` reports all cases passing.
- **Closed issue**: `providers-recovery-semantics`, `providers-download-validation`, `providers-signed-url-refresh`, `providers-legacy-checkpoint` (parsing and recovery parts), `providers-plugin-config-binding`.

### PRV-3

**Text path: file uploads, request limits and read-only retries**

- **Purpose**: Complete the legacy DeepSeek file upload, request budget details, tool schema handling and model list retries.
- **Prerequisites**: PRV-1.
- **Files**: Modify `crates/providers/src/text.rs`; modify `crates/providers/tests/text_protocols.rs`; create `crates/providers/tests/text_files.rs`.
- **Interfaces**: Implement `TextClient::with_file_cache`, `TextRequestLimits::node_generation()` and `TextRequest::validate_limits` declared by PRV-1; internal `DeepSeekFiles` (source recognition, upload, reference replacement).
- **Steps**:
  1. Source recognition: `api_url` is `https://api.deepseek.com`, with paths empty, `/v1`, `/anthropic` or `/anthropic/v1`, no user information, query or fragment, and the protocol is one of the three.
  2. Upload: images (jpeg/png/gif/webp) at most 64 MiB per file, at most 200 MiB in total and at most 600 images; `POST https://api.deepseek.com/files` with form fields `purpose=user_data`, `expires_after[anchor]=created_at`, `expires_after[seconds]=604800`, file name `openflow-<first 16 characters of the content SHA-256>.<extension>`, and the header `Connection: close`; the response must contain a non-empty `id` and `expires_at` (seconds) later than one hour from now, otherwise `BadResponse`; for the Anthropic protocol add `anthropic-beta: files-api-2025-04-14` (merging with existing values and deduplicating).
  3. References: OpenAI Chat uses `{type:"file", file_id}`, Responses uses `{type:"input_image", file_id}`, Anthropic uses `{type:"image", source:{type:"file", file_id}}`; uploaded files no longer count against the inline image budget.
  4. Cache: the key is (provider_id, content SHA-256), reused only when present and expiring later than one hour from now; on an invalid response (HTTP 400/404/422 with a body stating the file is expired, deleted, missing or not owned by this account), remove the cache entry, re-upload and retry once, returning the provider error if it still fails. Video input returns an explanatory text (such as "the current DeepSeek API does not accept video input", as a stable internal text block, not UI copy).
  5. Request budget: 20 MiB of images and 32 MiB request body by default; exceeding returns `RequestTooLarge` with the budget kind, limit, actual byte count and the index of the first over-limit image; an upstream 413 maps to `RequestBudget::Upstream`.
  6. Tool schema: strip `$defs` and `definitions` references before sending and inline them into a self-contained schema.
  7. Implement `validate_limits` and `node_generation()` (2000 messages, 1000 blocks per message, 32 tools, 100 KB tool arguments, 100 000 characters of system prompt, 8 MB overall).
  8. Serialize `MessageBlock::Video` and `Document`: return `Unsupported` when the protocol does not support them.
  9. `list_models` goes through `readonly::retry` with a 30-second deadline.
- **Caveats and pitfalls**:
  - Upload failures must not silently fall back to inline, which would hit budgets and mask errors.
  - Cache keys contain only content hashes and provider IDs, not keys.
  - `agent` session requests do not apply the `node_generation()` limits.
  - File content and hashes in file names must not be logged.
- **Tests**: `text_files.rs` uses `wiremock` to cover uploads and references for the three protocols, cache hits, expiry, one retry for invalid IDs, overruns and the in-memory `FileCache` fake; `text_protocols.rs` adds `$defs` stripping, 413 mapping, budget fields, `list_models` retries (one success, success after two failures, deadline exhaustion) and video block `Unsupported`.
- **Logging**: `debug` records source recognition results, uploaded byte counts and cache hits; invalid-ID retries are logged at `debug`; no request bodies.
- **i18n**: For `providers.request_too_large` parameter keys see PRV-1; no other user-visible text.
- **master source**: `apps/server/src/utils/ai/files.ts`, `requestFiles.ts`, `utils/ai/index.ts` (`portableTools`), `routes/ai/generate.ts`, `utils/ai/models.ts`.
- **Completion criteria**: The common commands (providers) exit 0; `cargo test -p providers --locked --test integration -- text_protocols:: text_files::` all pass.
- **Closed issue**: `providers-files-upload`, `providers-request-coverage` (text part), `providers-read-only-retries` (model lists).

### PRV-4

**Declarative templates: boundary enforcement and read-only retries**

- **Purpose**: Have tests prove the capability boundaries of version 1, and make price and balance follow read-only deadlines and retries.
- **Prerequisites**: PRV-1.
- **Files**: Modify `crates/providers/src/template.rs`; create `crates/providers/tests/template_adapter.rs`.
- **Interfaces**: No new public signatures; template parsing returns `InvalidConfig` for out-of-boundary fields.
- **Steps**:
  1. Price and balance requests go through `readonly::retry` (8 seconds for price, 20 seconds for balance).
  2. Reject out-of-boundary content during parsing: multipart or non-JSON submission bodies, expressions and concatenation, POST polling, remote `models` mappings, token refresh fields, unknown authentication types; error messages contain only field names.
  3. Submission, polling and read-only requests keep not following redirects; downloads are handled uniformly by `MediaClient` (PRV-2), and templates return only URLs.
  4. Keep `adapter_identity` as the SHA-256 of the definition content, and `connection_revision` from the registration configuration.
- **Caveats and pitfalls**:
  - Do not loosen any parsing rule of version 1; new capabilities must go through a new version and require an owner decision (see the module specification's open questions).
  - Rejection cases must assert the error variant and field name, not merely "failure".
- **Tests**: `template_adapter.rs`: one rejection case per row of the boundary table; price with one success, success after two failures, deadline exhaustion and cancellation; balance likewise; `Retry-After` exceeding the remaining deadline is not retried.
- **Logging**: Unknown template fields at `debug`; retries at `debug`; no URL queries or credentials.
- **i18n**: Follow `providers.invalid_config`; no additions.
- **master source**: `packages/providers/types.d.ts` (`modelsUrl` and `processMedia` are non-migrated), `utils/media/billing.ts`.
- **Completion criteria**: The common commands (providers) exit 0; `cargo test -p providers --locked --test integration -- template_adapter:: media_adapters::` passes.
- **Closed issue**: `providers-template-v1-limits`, `providers-read-only-retries` (template part).

### PRV-5

**Built-in Volcengine adapter: localization keys, modes and reference order**

- **Purpose**: Remove interface copy from the business crate and make the built-in adapter handle the new request fields.
- **Prerequisites**: PRV-1.
- **Files**: Modify `crates/providers/src/builtin.rs`; create `crates/providers/tests/builtin_adapter.rs`.
- **Interfaces**: All strings in the descriptor's `rules` are localization keys, with field names `titleKey` and `messageKey`, and key names prefixed with `providers.rules.volcengine.`.
- **Steps**:
  1. Change the Chinese rule titles, validation messages and descriptions in `builtin.rs` to keys, leaving no CJK characters in the descriptor.
  2. The adapter handles Seedance multi-reference input per the `VideoMode` array and `reference_order`; the descriptor declares whether reference order is supported, and ignores the field when unsupported.
  3. Submit, task and download deadlines continue to be declared by `MediaTimeouts` (300 seconds for submission, 45 minutes for tasks, 120 seconds for downloads).
  4. The model list stays overridable by settings; whether to add other model variants is decided by the owner (see the module specification's open questions), and this task adds no models.
- **Caveats and pitfalls**: The `label` of proprietary names such as the provider name may keep the original text; rule titles, validation messages and descriptions must all use keys, with no CJK characters left behind.
- **Tests**: `builtin_adapter.rs`: iterate all descriptor strings and assert no CJK; `VideoMode::References` mapping; `reference_order` ignored when unsupported; model override settings take effect.
- **Logging**: No new logging.
- **i18n**: Provide keys and `en` and `zh-CN` texts to `ui`; look up the old keys corresponding to the old copy in `resources/i18n/` and list them next to the new keys.
- **master source**: The rule forms of the legacy TS Volcengine provider (no longer reusable; copy source only), `packages/providers/types.d.ts` (`rules`).
- **Completion criteria**: The common commands (providers) exit 0; `cargo test -p providers --locked --test integration -- builtin_adapter:: media_adapters::` passes.
- **Closed issue**: `providers-builtin-ui-localization`; `providers-builtin-model-scope` closes after the owner provides the list and entries are added; `providers-request-coverage` (built-in adapter part).

### PRV-6

**Legacy checkpoint fixtures and recovery verification**

- **Purpose**: Use sanitized real legacy data to prove that legacy tasks can recover, and that each ID has only one active source.
- **Prerequisites**: PRV-2.
- **Files**: Create `crates/providers/tests/legacy_checkpoint.rs`; create `crates/providers/tests/fixtures/legacy/*.json`.
- **Interfaces**: None.
- **Steps**:
  1. Fixture source: the maintainer copies real `MediaGenerationCheckpoint` JSON (with `providerData`, `assets`, `assetCount`, `files`) from the legacy data directory, removing secrets, signed URL query parameters, paths and prompts, while preserving field order and unknown fields; record the sample source and sanitization rules in `crates/providers/tests/fixtures/legacy/README.md`, without personal information.
  2. Coverage: complete artifacts, partial artifacts, expired URLs, missing adapter identity, no remote identifier, and Colab-style records with only `providerData` (`jobId + kind`).
  3. Implement `legacy_task_data` with a fake adapter and assert that recovery does not submit; registering a second source with the same ID returns `InvalidConfig`.
- **Caveats and pitfalls**: Fixtures must not contain real signed URLs; do not write sample paths outside the README.
- **Tests**: `legacy_checkpoint.rs`: one case per fixture, asserting terminal states, zero submissions and verified indices being skipped.
- **Logging**: None.
- **i18n**: None.
- **master source**: `apps/server/src/utils/media/generation.ts`, `tasks.ts`.
- **Completion criteria**: The common commands (providers) exit 0; `cargo test -p providers --locked --test integration legacy_checkpoint::` reports all passing; `app`'s integration tests pass with the same fixtures (verified by the app task).
- **Closed issue**: `providers-legacy-checkpoint` (together with app integration tests), `providers-legacy-typescript-migration` (single active source part; inventory and interface are app tasks).

### PRV-7

**Cross-platform network, cancellation and performance measurement**

- **Purpose**: Record TLS root certificate sources, environment proxies, cancellation drain and performance numbers on three platforms, providing evidence for whether to switch the system trust store.
- **Prerequisites**: PRV-2, PRV-3.
- **Files**: Create `crates/providers/tests/platform_network.rs`.
- **Interfaces**: None.
- **Steps**:
  1. Use `wiremock` and a local TCP proxy in the test (`tokio::net::TcpListener`; if that feature is not visible in dev-dependencies, add the `net` feature to the `tokio` dev dependency in `crates/providers/Cargo.toml`, without adding a dependency) to cover: text streams, polling and downloads behind an environment-variable proxy; cancellation of a long SSE; cancellation of a 100 MiB download.
  2. Add `#[ignore]` `measure_*` tests that output first-event latency, download peak memory (reading process RSS) and the time from cancellation to stream end, without assertions.
  3. Run once each on Windows, Linux and macOS, and write results and differences into the body of `issues/providers-cross-platform-network.md` and `issues/providers-performance-metrics.md` (preserving file structure).
- **Caveats and pitfalls**: Do not access the external network; TLS root behavior (`rustls-tls` uses only bundled webpki roots) is only recorded, not changed in this task.
- **Tests**: As above.
- **Logging**: No additions.
- **i18n**: None.
- **master source**: None (new verification).
- **Completion criteria**: `cargo test -p providers --locked --test platform_network` passes on three platforms; `cargo test -p providers --locked --test platform_network -- --ignored --nocapture measure` runs successfully on three platforms with output recorded. There is no CI configuration in the repository; platform results are recorded in the PR description and the issue files above.
- **Closed issue**: `providers-cross-platform-network`, `providers-performance-metrics`.

### PRV-8

**Replay of real provider protocol recordings**

- **Purpose**: Verify three-protocol parsing with real sanitized recordings, covering blind spots that synthetic fixtures alone leave.
- **Prerequisites**: PRV-3.
- **Files**: Create `crates/providers/tests/real_replay.rs`; create `crates/providers/tests/fixtures/real/<protocol>-<provider>.sse`.
- **Interfaces**: None.
- **Steps**:
  1. Fixture source: a maintainer holding real keys records one streaming response for each provider actually used and each protocol (including one tool call and one thinking block), deletes keys, accounts and request IDs, replaces reply and prompt bodies with placeholder text, preserves event order and field structure, and records the form of the recording command (without keys) in a `README.md` in the same directory.
  2. `real_replay.rs` replays with `wiremock` and asserts the `TextEvent` sequence, usage and finish reasons.
- **Caveats and pitfalls**: Recordings do not enter the default networked tests; real integration stays in the manual checklist.
- **Tests**: One replay case per recording.
- **Logging**: None.
- **i18n**: None.
- **master source**: None.
- **Completion criteria**: `cargo test -p providers --locked --test real_replay` passes, and `crates/providers/tests/fixtures/real/` contains at least one real recording per protocol.
- **Closed issue**: `providers-real-protocol-fixtures`.

### PRV-9

**Scripted verification of the Wasm plugin port**

- **Purpose**: Pin down a behavior baseline for the plugin port with a scripted fake before the real Colab component exists.
- **Prerequisites**: PRV-1, PRV-2.
- **Files**: Create `crates/providers/tests/plugin_port.rs`.
- **Interfaces**: None.
- **Steps**:
  1. Implement a scripted `MediaProviderPlugin`: bind configuration and secrets at construction, with `remote_id` shaped like `jobId` and `provider_data.extra` carrying `kind`.
  2. Cover the scenarios of the legacy `providers.test.mjs`: submission, polling, recovery, continuing after a save failure post-acceptance (without cancelling remotely), cancellation not cancelling remotely, retries, and `legacy_task_data`.
- **Caveats and pitfalls**: The real Colab component and the provider world of plugins are not part of this task.
- **Tests**: As above.
- **Logging**: None.
- **i18n**: None.
- **master source**: `providers/colab.ts` and `providers.test.mjs` of the legacy Colab adaptation repository (an external repository; see the issue history).
- **Completion criteria**: The common commands (providers) exit 0; `cargo test -p providers --locked --test integration plugin_port::` passes; the real component passes the same scenarios in `app` integration tests (handled by the plugins and app tasks).
- **Closed issue**: `providers-colab-wasm-host` (the providers-side baseline; the component and host are handled by plugins/app, and the issue is not moved out before both complete).

## agent

### AG-1

**Contract layer: ports, scopes, team model and error codes**

- **Purpose**: Fix the contracts for `ModelResolver`, `ToolProvider`, `RemoteTeamPort`, `close_session`, the temporary session API and so on, so AG-3 to AG-9 can each be implemented independently.
- **Prerequisites**: None. Read [contracts](../../architecture/modules/agent.md#contracts) and [run assembly and tool scope](../../architecture/modules/agent.md#run-assembly-and-tool-scopes) of the [agent module specification](../../architecture/modules/agent.md).
- **Files**: Modify `crates/agent/src/contracts.rs`; modify `crates/agent/src/agent.rs` (re-exports).
- **Interfaces**: Declare per the specification's contracts section: `ModelResolver`, `ModelResolveRequest`, `ToolProvider`, `ToolRequest`, `ToolScope`, `RemoteTeamPort`, `RemoteTeamRequest`, `RemoteTeamReply`, `TeamSummary`, `TeamCatalog::{list, write_resource}`, the extended `TeamDefinition` (entry point, members' delegation/tools/skills/knowledge, team-private tools, resource scope), `SessionListing`, the new return type of `SessionStore::list`, `AttachmentStore::snapshot_media`, `MentionMedia`, `ToolContext::{plan_active, progress}`, `ToolUpdate`, `ToolOutput::{details, usage}`, `SkillEntry::display_name`, `AgentRuntime::close_session`, the temporary session API (`create_temporary`, `run_temporary`, `control_temporary`, `submit_client_tool_result`) and its types, and the new error codes `agent.unsupported_reasoning_effort`, `agent.mention_invalid`, `agent.nothing_to_compact`; `AgentDependencies` replaces the static `tools` with `tool_provider`, `model_resolver` and `remote_teams`; `RunOutcome` has only one definition.
- **Steps**:
  1. Add types and traits in `contracts.rs` per the interface list, adding `#[non_exhaustive]` and constructors to new public types, and stable codes and `AppError` mappings to new `AgentError` variants.
  2. Have the implementations of new methods return `AgentError::InvalidCommand` (temporary sessions and `close_session`) or empty implementations first, so the crate compiles; behavior is filled in by later tasks.
  3. Mechanically change existing tests and call sites in `runtime.rs` and `automation.rs` that fail to compile due to the `tools` field and the `SessionStore::list` return type; change the helper in `tests/runtime.rs` that constructs dependencies to use a fake `ToolProvider` returning a fixed tool set.
  4. Cover in `contracts.rs` unit tests: stable code strings of new error codes, constructors of `ToolScope` and `ToolRequest`, and serde round-trip of `TeamDefinition` (using the `team.json` shape of `storyboardTeam`).
- **Caveats and pitfalls**:
  - Do not change behavior; the `AgentDependencies` change is breaking, affecting only code that instantiates it (`crates/app` and tests), and the PR description lists call sites.
  - New fields of `ToolOutput` must have `Default`, and the old constructors `text`/`failure` stay usable.
  - Do not write any interface copy in contracts.
- **Tests**: The unit tests above; the existing `cargo test -p agent --locked` all pass.
- **Logging**: Contract declarations perform no IO and log nothing.
- **i18n**: Three new error code keys (`agent.unsupported_reasoning_effort`, `agent.mention_invalid`, `agent.nothing_to_compact`), added by `ui`.
- **master source**: `apps/server/src/agent/runtime/types.ts`, `teams/index.ts`, `tools/subAgent.ts`, `utils/singleAgent/index.ts`.
- **Completion criteria**: The common commands (agent) exit 0; `cargo test -p agent --locked --lib contracts` passes.
- **Closed issue**: Contract parts of `agent-tool-scope-and-provider`, `agent-automation-model-config`, `agent-runtime-state-release`, `agent-session-list-full-loads`, `agent-team-definition`, `agent-temporary-session`, `agent-mentions-snapshot`, `agent-run-preparation`.

### AG-2

**Split runtime.rs (without changing behavior)**

- **Purpose**: `runtime.rs` is nearly 5000 lines, so later tasks cannot run in parallel. Split files by responsibility first, so the files of AG-3 to AG-9 are disjoint.
- **Prerequisites**: AG-1.
- **Files**: Modify `crates/agent/src/runtime.rs`, `crates/agent/src/agent.rs`; create `crates/agent/src/turn.rs`, `context.rs`, `builtin_tools.rs`, `session_list.rs`, `attachments.rs`, `mentions.rs`, `team.rs`, `temporary.rs`, `automation_tool.rs`.
- **Interfaces**: No additions; every moved function keeps its signature, with visibility changed to `pub(crate)`.
- **Steps**:
  1. Move `model_turn`, `publish_retry`, `retry_wait`, `consume_turn`, the streaming text update functions and `persist_assistant` to `turn.rs`.
  2. Move `build_request`, `build_context`, `image_blocks`, `apply_mentions`, `reasoning_replay`, `build_system_prompt` and their helpers to `context.rs`.
  3. Move `PlanTool`, `GoalGetTool`, `GoalUpdateTool`, `SubAgentTool`, `ReportTool`, `SessionQuestionSink` and the sub-agent helpers to `builtin_tools.rs`.
  4. Move the body of `list_sessions` to `session_list.rs`, with `AgentRuntime::list_sessions` only calling it.
  5. Move `persist_tool_result` to `attachments.rs`.
  6. Create `mentions.rs`, `team.rs`, `temporary.rs` and `automation_tool.rs` as empty files containing only module documentation comments, and declare them in `agent.rs`.
  7. Run all existing tests and confirm they all pass without any assertion being modified.
- **Caveats and pitfalls**: Do not merge or reorder logic; adjust `use` paths only as needed to compile; do not change test files.
- **Tests**: The existing `cargo test -p agent --locked` all pass, with the same number of cases as before the split (give the before and after numbers in the PR description).
- **Logging**: Do not change any logging statements.
- **i18n**: None.
- **master source**: None.
- **Completion criteria**: The common commands (agent) exit 0; `git diff --stat` shows fewer lines in `runtime.rs`, and moved code is unchanged (verify with `git diff --color-moved`).
- **Closed issue**: None (a prerequisite for later tasks).

### AG-3

**Automation manager rework and the manageAutomation tool**

- **Purpose**: Let multiple automations run in parallel, be updated and cancelled while running, run with the resolved model, and let the model manage automations.
- **Prerequisites**: AG-1, AG-2.
- **Files**: Modify `crates/agent/src/automation.rs`, `schedule.rs`; modify `crates/agent/src/automation_tool.rs`; modify `crates/agent/tests/automation.rs`.
- **Interfaces**:
  - The `manageAutomation` tool (the `ToolDefinition` name matches the legacy version), with a `command` parameter that is a union carrying `action`: `list`, `create`, `edit`, `pause`, `resume`, `run`, `cancel`, `delete`.
  - Internal `AutomationManager`: holds the document and lease, with `active: HashMap<RunId, JoinHandle>`.
- **Steps**:
  1. The manager always holds the document and lease; claiming is one short read-modify-write with a re-read on conflict; on claim, truncate that task's `runs` to the latest 30.
  2. One finishing task per `RunId`, merging results into the freshly reloaded snapshot when done; the scheduling loop does not wait for run completion after claiming.
  3. Check whether the bound session is busy before claiming, retrying after about 3 seconds if so; storage read/write errors back off with increasing intervals (starting at 1 second, capped at 30 seconds).
  4. `run_options` resolves the model through `ModelResolver`, removing the fixed `openai-completions`, `262144` and `32768`; when resolution fails, keep the record and report a typed state such as `agent.automation_unavailable`.
  5. Directory matching goes uniformly through `AutomationStore::workspace_for_directory`, removing other path comparisons.
  6. During a run, `update_automation` updates, pauses and cancellations take effect by `id` and `revision`; cancellation propagates to the corresponding run.
  7. `stop_automations` propagates cancellation to all in-flight runs, waits within one total deadline, and returns `agent.shutdown_timeout` on timeout.
  8. Implement `manageAutomation` in `automation_tool.rs`: `after` seconds become `once`, `once` takes an ISO time with offset, `interval` is at least 300 seconds, `destination` is `current` or `new`, changes require `id` and `revision`, changes are rejected in plan mode (`ToolContext::plan_active`), and output includes the time zone, local time and task list.
- **Caveats and pitfalls**:
  - The lease exists only inside the manager and is not available to run tasks; run finishing must not hold the document for more than one read-modify-write.
  - On restart, leftover `running` states are repaired per the specification and must not be replayed automatically.
  - The tool is registered only in the `Main` scope (wired by AG-7); this task only provides the tool implementation.
- **Tests**: `tests/automation.rs`: two tasks become due at the same time and both model requests start before the first finishes; updates and cancellation during a run; a busy session retried after 3 seconds; storage error backoff; `runs` ≤30 after claiming; `stop_automations` cancels everything and returns within the deadline; each `manageAutomation` action, revision conflicts, `after`, `destination` and plan-mode rejection; the protocol and limits returned by `ModelResolver` are used.
- **Logging**: Claiming, cancellation and finishing log `info` in the same run span (fields `run_id`, `task_id`, duration, stable code); faults found during recovery log `warn`; do not log prompts or replies.
- **i18n**: Follow `agent.automation_*` and `agent.shutdown_timeout`; no additions.
- **master source**: `apps/server/src/agent/runtime/automations.ts`, `schedule.ts`, `tools/automation.ts`.
- **Completion criteria**: The common commands (agent) exit 0; `cargo test -p agent --locked --test integration automation::` passes.
- **Closed issue**: `agent-automation-serial-dispatch`, `agent-automation-model-config`, `agent-automation-tool`.

### AG-4

**Session files: read-only projection of corrupt sessions and list caching**

- **Purpose**: One bad file no longer fails the whole list; listing no longer repeatedly parses unchanged files one by one.
- **Prerequisites**: AG-1, AG-2.
- **Files**: Modify `crates/agent/src/session.rs`, `crates/agent/src/session_list.rs`; create `crates/agent/tests/session_files.rs`.
- **Interfaces**: `SessionDocument::parse_confirmed_prefix(bytes: &[u8]) -> ConfirmedSession` (including confirmed entries, original bytes and error position); `session_list::list(...)` caches `SessionSummary` by (file, revision).
- **Steps**:
  1. Implement partial read-only parsing: parse line by line, collecting prefix entries whose structure, ID and parent are all confirmable, and stop at the first unconfirmable line.
  2. `session_list::list`: call `SessionStore::list` to obtain a `SessionListing`; use cached summaries for files whose revision is unchanged; only `load` and parse changed or uncached files. Files that fail to parse or read get a summary with `readonly: true`, taking the session ID and name from the confirmable header and prefix entries, and using the file name when the header is unconfirmable.
  3. Opening a corrupt session returns a read-only document (wired into `open_session` by AG-7).
- **Caveats and pitfalls**: Partial parsing must not allow rewriting; all write commands on a read-only document return `agent.session_invalid`, and the original file bytes stay unchanged.
- **Tests**: `session_files.rs`: a directory containing truncated lines, bad JSON, duplicate IDs, a future version, duplicate parent files and several good files; the listing returns all good files and includes read-only entries; a second listing does not call `load` (use a counting fake `SessionStore`); after a revision change only that file is re-read; original bytes are unchanged.
- **Logging**: `debug` records cache hit and re-read counts; corrupt files log `warn` (fields `file`, `error.code`), without content.
- **i18n**: Follow `agent.session_invalid`.
- **master source**: `apps/server/src/agent/runtime/sessions.ts` (`listAgentSessions`, `getAgentSession`).
- **Completion criteria**: The common commands (agent) exit 0; `cargo test -p agent --locked --test integration session_files::` passes.
- **Closed issue**: `agent-corrupted-session-projection` (together with AG-7), `agent-session-list-full-loads`.

### AG-5

**Turn: retry limits, steering rebuild, failed fragment persistence and decode timing**

- **Purpose**: Give retry waits a limit, get steering into the next request, persist and suppress failed fragments like the legacy version, and make generation speed statistics available.
- **Prerequisites**: AG-2.
- **Files**: Modify `crates/agent/src/turn.rs`; create `crates/agent/tests/retry.rs`.
- **Interfaces**: Internal: `retry_wait` returns `RetryWake { Elapsed, Steered, Cancelled }`; `model_turn` rebuilds the request on `Steered`.
- **Steps**:
  1. `retry_wait`: when the provider suggests a wait over 60 seconds, do not wait and return that error directly; otherwise back off per the suggested value or 2, 4 and 8 seconds.
  2. Only a newly queued `steering` user message wakes the backoff; `followUp` does not. After waking, rebuild the context and generate a new request with the latest context, not reusing the request from before the wait.
  3. When `consume_turn` hits a recoverable stream error, keep the collected `Turn` and write an assistant message with `stopReason: "error"` and usage through `persist_assistant`; when the first event of the next attempt arrives, append `openflowRetriedMessage { messageId }`.
  4. Record the monotonic time of the first content delta and compute `decode_ms` when the stream ends; `persist_assistant` appends `openflowTiming` only when output tokens are >0 and `decode_ms` is >0.
- **Caveats and pitfalls**:
  - Do not write `openflowRetriedMessage` on cancellation; committed records are kept.
  - Failed fragment usage counts toward statistics but is not shown in the history projection.
- **Tests**: `tests/retry.rs`: `Retry-After` of 59, 60 and 61 seconds; `followUp` does not wake; `steering` wakes and the request contains the steering message; failure at the first event, failure mid-stream, cancellation during backoff, successful retry then reopening the snapshot does not show suppressed fragments; timing cases (first token latency, long stream, cancellation, empty output, tool calls only) assert that the snapshot's `tokens_per_second` is non-empty.
- **Logging**: Retries log `debug` (fields `attempt`, `wait_ms`, `error.code`); giving up logs `warn`; do not log requests or reply content.
- **i18n**: Follow `agent.provider_error`; no additions.
- **master source**: `apps/server/src/agent/runtime/requests.ts`, `sessions.ts` (`getAgentStats`), `index.ts` (`openflowTiming`); the default maximum retry wait is 60000 ms.
- **Completion criteria**: The common commands (agent) exit 0; `cargo test -p agent --locked --test integration retry::` passes.
- **Closed issue**: `agent-retry-fragment-persistence`, `agent-retry-deadline`, `agent-token-rate-timing`.

### AG-6

**Context: attachments, image budgets, mention snapshots and skill commands**

- **Purpose**: Restore the legacy attachment and mention handling at send time, and make image references persistable and reopenable.
- **Prerequisites**: AG-1, AG-2, PRV-1 (the video and document blocks of `MessageBlock`).
- **Files**: Modify `crates/agent/src/context.rs`, `attachments.rs`, `mentions.rs`; create `crates/agent/tests/context.rs`.
- **Interfaces**: `mentions::validate(prompt, mentions) -> Result<(), AgentError>`, `mentions::snapshot(store, workspace, mentions, saved) -> Result<SnapshotResult, AgentError>`; `Attachment` gains `content: Option<String>` (only for `text/plain`).
- **Steps**:
  1. Implement mention validation rule by rule per the specification (UUID, source, `dataType` matching the value, depth ≤32, ≤10 000 elements, serialization ≤100 000, at most 20 mentions, total length ≤500 000, every body marker matching a mention ID and appearing at most once, mentions allowed without a marker), returning `agent.mention_invalid` on failure.
  2. Mention snapshots: copy media and asset mentions through `AttachmentStore::snapshot_media`, not copying content already saved under the same content, and cleaning up this run's copies on failure; write the result into `openflowUserMessage`.
  3. Text attachments: `build_context` puts `content` into the attachment JSON; overruns and invalid UTF-8 are rejected by `app` at send time, and `agent` returns `agent.attachment_invalid` for over-limit `content`.
  4. Video attachments and video mentions are projected as `MessageBlock::Video`; when the provider does not support them, send an explanatory text.
  5. `persist_tool_result` externalizes images through `AttachmentStore::publish` and appends `openflowImageAttachment`.
  6. Image budget: counted by image blocks; when over budget, the oldest are offloaded first, `openflowImageOffload { images, thinking }` is appended before the request is rebuilt, rebuilding at most 4 times, and still over returns `agent.context_overflow`; the thinking hash equals the assistant message content hash.
  7. `/skill:<name>` expands into a `<skill name location>` block followed by the arguments; when the skill does not exist, send as is; `SkillEntry::display_name` is used by the interface.
  8. Resource precedence: non-empty fields of `PromptResources` override `HostEnvironment`, then the host environment, then built-in defaults.
- **Caveats and pitfalls**: Non-text attachments must not be read into memory; `openflowImageOffload` records must be persisted before the rebuilt request; a failed mention snapshot must clean up copied files.
- **Tests**: `tests/context.rs`: each mention rule, snapshots and cleanup, text attachments (BOM, overrun, invalid UTF-8), video blocks and unsupported notices, first image save and cache reuse, budget offload and the 4-time limit, reopen recovery, hash mismatches and out-of-range references, `/skill:` expansion, resource precedence.
- **Logging**: `debug` records the number of offloaded images and rebuild count; do not log attachment bodies or content beyond paths.
- **i18n**: `agent.mention_invalid`, `agent.attachment_invalid` and `agent.context_overflow` follow existing or new keys.
- **master source**: `apps/server/src/agent/runtime/mentions.ts`, `index.ts`, `requests.ts`, `imageAttachments.ts`, `resources.ts`, `skills/index.ts`.
- **Completion criteria**: The common commands (agent) exit 0; `cargo test -p agent --locked --test integration context::` passes.
- **Closed issue**: `agent-text-attachment-inlining`, `agent-image-attachment-persistence`, `agent-mentions-snapshot`, `agent-run-preparation` (skills and resources parts).

### AG-7

**Run assembly, scopes, lifecycle and run preparation**

- **Purpose**: Register tools per scope, release session and run state, and implement the naming and thinking-level rules of the preparation phase.
- **Prerequisites**: AG-1, AG-2.
- **Files**: Modify `crates/agent/src/runtime.rs`, `crates/agent/src/modes.rs`; create `crates/agent/tests/lifecycle.rs`.
- **Interfaces**: Implement `AgentRuntime::close_session`; `run_tools` obtains host tools through `ToolProvider` and registers built-in tools per the specification's scope table.
- **Steps**:
  1. `run_tools` sends a `ToolRequest` to `ToolProvider`; when a host tool and a built-in tool share a name, return `agent.tool_duplicate`.
  2. Built-in tools are registered per the scope table; compaction, goal starts and automation commands on child sessions return `agent.invalid_command`.
  3. Plan-mode restrictions are enforced uniformly at the scheduling entry point; `ToolContext::plan_active` returns the current branch state, inherited by child runs.
  4. User runs do not go through `RunAdmission` (only `InternalRun` does), keeping existing behavior as already documented.
  5. `close_session`: stop accepting new runs, wait for in-flight runs to finish and then release session state; after a run registers its terminal state, keep it by weak reference until `Done` is taken and then release it; `stop` on a released run returns `agent.run_not_found`; `open_session` returns a read-only handle for corrupt files (integrates AG-4).
  6. Automatic naming of the first message (when initiated by automation, with attachments, with mentions or starting with `/skill:`, persist `session_info`, truncated to 60 characters, with name sources in the specification's order).
  7. Thinking level: `Some(Off)` when the model has no `off` level becomes `None`; a level outside the model's levels returns `agent.unsupported_reasoning_effort`; when `None`, the effective level is `Off` and `openflowReasoning` writes `null`.
  8. Explicit compaction of an empty branch returns `agent.nothing_to_compact`.
- **Caveats and pitfalls**: Closing a session must let runs finish before releasing, otherwise finishing writes fail; releasing by weak reference must not lose the terminal state of `RunCompletion`.
- **Tests**: `tests/lifecycle.rs`: `tool_scope` (built-in tool sets of the four scopes, duplicate host tool names, child session command rejection, plan mode inherited by child runs); open/close/reopen, terminal state re-fetch, sending after close, closing during a run, cleanup of many runs; `naming` (the four triggers and truncation); thinking level normalization and errors; empty branch compaction.
- **Logging**: Session open and close log `info` (fields `session_id`, duration); release counts log `debug`; do not log message content.
- **i18n**: For keys such as `agent.unsupported_reasoning_effort` and `agent.nothing_to_compact` see AG-1.
- **master source**: `apps/server/src/agent/runtime/index.ts`, `sessions.ts`, `model.ts`.
- **Completion criteria**: The common commands (agent) exit 0; `cargo test -p agent --locked --test integration lifecycle::` passes.
- **Closed issue**: `agent-tool-scope-and-provider`, `agent-runtime-state-release`, `agent-corrupted-session-projection` (together with AG-4), `agent-run-preparation`.

### AG-8

**Teams and sub-agents**

- **Purpose**: Implement the complete team model, the `tasks[]` form of `subAgent`, member tools, peer messages and `inputRequired`.
- **Prerequisites**: AG-1, AG-2.
- **Files**: Modify `crates/agent/src/builtin_tools.rs`, `crates/agent/src/team.rs`; create `crates/agent/tests/team.rs` and `crates/agent/tests/fixtures/storyboard-team/` (sanitized copies of `team.json` and member files from `packages/teams/storyboardTeam`).
- **Interfaces**: `subAgent` parameters `tasks[]` (`name`≤80, `task`≤24 000, optional `team`, `taskId`, `contextId`); `delegate`, `teamResources`, `requestInput`, `listAgents` and `sendAgentMessage` tools.
- **Steps**:
  1. Change `SubAgentTool` to `tasks[]`, executed concurrently within the batch, emitting the latest progress of each item through `ToolContext::progress`, returning states and accumulated usage (merged once per run ID).
  2. Local teams: resolve the entry member through `TeamCatalog::load`; member runs get `teamResources` (authorized paths only, with writes through `write_resource`), `delegate` when there are `delegates`, and `requestInput` when supplementary input is allowed; member instructions are appended as a system prompt section.
  3. Remote teams: when `team` points to a remote team, go through `RemoteTeamPort`; `taskId` and `contextId` are valid only for remote teams; `InputRequired` maps to `inputRequired` and preserves IDs.
  4. `listAgents` and `sendAgentMessage`: reuse the parent-child identity checks in `modes.rs`, write `agentMessage` into the target session, and start a turn when `startsTurn` is true.
  5. When a child session has pending questions, the parent run reports `inputRequired` and pauses subsequent operations in the same batch.
- **Caveats and pitfalls**: Member tools must not widen host permissions; forged or corrupt parent-child relationships are denied authorization; parallel tasks not modifying the same file is a model constraint, not enforced by this task.
- **Tests**: `tests/team.rs`: entry delegation with the `storyboard-team` fixture, access to resources outside the authorized scope being rejected, `tasks[]` concurrency and progress, remote `inputRequired` continuation, peer message round-trips, forged parent-child relationships rejected, usage merging; `subagent_delegates_and_records_result` in `tests/runtime.rs` does not regress.
- **Logging**: Record parent and child run IDs, states and durations (`info`); authorization denials log stable codes; do not log task bodies.
- **i18n**: Follow `agent.*`; no new text.
- **master source**: `apps/server/src/agent/teams/index.ts`, `teams/remote.ts`, `tools/subAgent.ts`, `tools/agentTeam.ts`, `runtime/agentTeam.ts`, `runtime/subAgent.ts`, `runtime/delegation.ts`, `packages/teams/storyboardTeam/team.json`.
- **Completion criteria**: The common commands (agent) exit 0; `cargo test -p agent --locked --test integration -- team:: runtime::` passes.
- **Closed issue**: `agent-team-peer-messaging`, `agent-team-definition`.

### AG-9

**Temporary sessions**

- **Purpose**: Provide in-memory temporary sessions for the `AssistantPort` of `previz` to use through `app`.
- **Prerequisites**: AG-1, AG-2.
- **Files**: Modify `crates/agent/src/temporary.rs`; create `crates/agent/tests/temporary.rs`.
- **Interfaces**: `create_temporary`, `run_temporary`, `control_temporary`, `submit_client_tool_result` (see the specification's [temporary sessions](../../architecture/modules/agent.md#temporary-sessions)).
- **Steps**:
  1. Session table (memory only); only one run is allowed at a time, and repeats return `agent.run_active`.
  2. Tool references are resolved through `ToolProvider` (the `Temporary` scope), rejecting duplicates wholesale; client tools have only definitions and, when executed, emit a `ClientTool` event and wait for `submit_client_tool_result`.
  3. State machine `Idle`, `Running`, `Pausing`, `Paused`; pausing takes effect before the next tool call or model request, and `Paused` is entered only after in-flight actions finish.
  4. `Stop` cancels the current run and waits for cleanup; `Close` cancels the run, ends pending client calls and releases the session; a control request with a mismatched run ID returns `agent.invalid_command`.
  5. Run options: at most 16 images, at most 10 MiB each, at most 64 MiB in total, `include_tool_results`, `compaction` off by default; model errors, length truncation and cancellation finish with stable codes.
- **Caveats and pitfalls**: Do not write session files or `openflow*` records; the private working directory is created and deleted by `app`.
- **Tests**: `tests/temporary.rs`: client tool round-trips, incremental results, pause and resume, stop, pending calls ended on close, run ID mismatches, repeated runs, duplicate names, image limits.
- **Logging**: Session creation and close log `info`, without prompts or tool parameters.
- **i18n**: Follow `agent.*`.
- **master source**: `apps/server/src/utils/singleAgent/index.ts`, `routes/singleAgent/*`.
- **Completion criteria**: The common commands (agent) exit 0; `cargo test -p agent --locked --test integration temporary::` passes.
- **Closed issue**: `agent-temporary-session`.

## connectors

### CN-1
**Browser verifies HTTPS certificates**

- **Purpose**: `chromiumoxide` 0.9.1's default configuration ignores certificate errors; change it to explicit verification.
- **Prerequisites**: None.
- **Files**: Modify `crates/connectors/src/browser.rs`, `crates/connectors/tests/browser.rs`.
- **Interfaces**: No new public items; certificate failures map to the existing `connectors.browser_navigation_failed`.
- **Steps**:
  1. At the `RealBackend` connection site, change `Browser::connect(&websocket)` to `Browser::connect_with_config(&websocket, HandlerConfig { ignore_https_errors: false, ..HandlerConfig::default() })`.
  2. In navigation results, classify certificate error text as `browser_navigation_failed`, with public errors containing no URL.
  3. Verify the configuration is passed through with a test-constructed self-signed HTTPS site (before the CN-10 certificate fixture, this task asserts the configuration value at the fake backend layer).
- **Caveats and pitfalls**: `HandlerConfig` fields are public in 0.9.1; do not use private fields beyond `..Default::default()`; `Browser::connect` is kept for paths no longer used and must not be called again.
- **Tests**: `tls_errors_fail_navigation` (the fake backend asserts the configuration `ignore_https_errors == false` and that navigation errors map to the stable code); the real browser version is an `-- --ignored` case using a loopback self-signed HTTPS service.
- **Completion criteria**: `cargo test -p connectors --locked --test integration browser::tls_errors_fail_navigation` passes; `cargo test -p connectors --locked --test integration browser:: -- --ignored tls_errors_fail_navigation` passes on macOS. Common completion criteria (crate `connectors`).
- **Logging**: Follow the module default target; navigation failures log the stable code without URLs.
- **i18n**: Follow `error.connectors.browser_navigation_failed`; no new keys.
- **master source**: `apps/server/src/agent/tools/browser/` (legacy browser launch and navigation handling, without ignoring certificate parameters).
- **Closed issue**: [connectors-browser-tls-ignored](../../../archive/issues/connectors-browser-tls-ignored.md).

### CN-2
**MCP credentials, import results and durable approval digests**

- **Purpose**: Unify the credential entry point, make `parse_import` report skipped `sse` entries, remove `agent_name`, and provide approval digests.
- **Prerequisites**: None.
- **Files**: Modify `crates/connectors/src/mcp.rs`, `crates/connectors/tests/mcp.rs`, create or modify `crates/connectors/tests/fixtures/mcp/`.
- **Interfaces** (add `McpImportOutcome`, `McpImportSkipped`, `McpImportSkipReason`, `ApprovalDigest`, `McpServerRecord::approval_digest`, `McpConnectConfig::with_secret_header`; delete `McpConnectConfig::with_bearer_token` and `McpTool::agent_name`):
  - Breaking: the `parse_import` return type changes from `Vec<McpServerDraft>` to `McpImportOutcome`; `McpTool` loses one field. Consumers: `app` ([connectors assembly work order T7](../tasks/connectors.md#t7-application-assembly-and-headless-acceptance), APP-7, APP-8, APP-9).
- **Steps**:
  1. `headers` of `McpTransport::StreamableHttp` stores only header names; header values enter connections only through `with_secret_header(name, Secret)`.
  2. `parse_import` produces `McpImportSkipped` for `sse` entries and imports the rest as usual.
  3. Delete `agent_name` and `agent_tool_name`; their naming tests move into `connector_tools.rs` in APP-8.
  4. `approval_digest`: compute SHA-256 over the normalized transport configuration (command, arguments, environment names and value hashes, working directory, URL, header names) and the bundle tree digest; names, enabled flags and header values do not enter the digest.
- **Caveats and pitfalls**: Normalization must be stable (sorting, `BTreeMap`); do not log the digest input containing `Secret` values; grep all callers before deleting `with_bearer_token`.
- **Tests**: `json_import_is_validated_as_one_batch` (changed so `sse` entries are skipped), `diagnostics_do_not_expose_credentials`, `approval_digest_tracks_configuration`.
- **Completion criteria**: The three cases above pass in `cargo test -p connectors --locked --test integration mcp::`, plus the common completion criteria.
- **Logging**: No new logging; digests and credentials are not logged.
- **i18n**: None.
- **master source**: `mcpServerSchema` in `apps/server/src/mcp/`, and the legacy import parsing.
- **Closed issue**: [connectors-credential-model](../../../archive/issues/connectors-credential-model.md), [connectors-durable-approval](../../../archive/issues/connectors-durable-approval.md) (connector side), [connectors-mcp-host-contract](../../../archive/issues/connectors-mcp-host-contract.md).

### CN-3
**MCPB manifests 0.1 to 0.4, signature status and runtime probing**

- **Purpose**: Accept all official manifest versions, report signature status, and provide runtime probing that is not part of preflight.
- **Prerequisites**: None.
- **Files**: Modify `crates/connectors/src/mcp_bundle.rs`, `crates/connectors/tests/mcp_bundle.rs`, create `crates/connectors/tests/fixtures/mcp_bundle/`.
- **Interfaces** (add `McpBundleSignatureStatus`, `McpBundleRuntime::probe`; `McpBundlePreview`, `McpBundleInstallPlan` and `McpBundleRecord` gain signature status fields, an incremental change whose consumer is `app`).
- **Steps**:
  1. `manifest_format_version` accepts 0.1, 0.2, 0.3 and 0.4, and `manifest_version` and `dxt_version` must be equal when both exist.
  2. Recognize `MCPB_SIG_V1`, a 4-byte little-endian length, PKCS#7 and `MCPB_SIG_END` at the end of the raw bytes, yielding `Unsigned`, `PresentUnverified { block_sha256 }` or `Malformed`, without cryptographic verification.
  3. Parse the ZIP on the raw bytes including the signature block, without stripping it (`zip` 9.9 errors when the end record comment length exceeds the file).
  4. `McpBundleRuntime::probe(kind, path)`: run `<path> --version` in a minimal environment, 5 seconds, at most 256 bytes of output; `inspect` and `plan_install` read only probed runtimes and are synchronous functions.
- **Caveats and pitfalls**: The signature block is not treated as a trust basis, and the interface must show "unverified"; the official `mcpb sign` adds the block length to the end record comment length, so samples must cover both adjusted and unadjusted forms.
- **Tests**: `static_mcpb_manifests_preview_without_execution` (four versions and `dxt_version`), `mcpb_signature_block_is_reported_without_trust`, `runtime_probe_reads_version_with_minimal_environment` (fake executable).
- **Completion criteria**: The three cases pass in `cargo test -p connectors --locked --test integration mcp_bundle::`, plus the common completion criteria.
- **Logging**: `probe` records only runtime type, duration and stable code; no paths.
- **i18n**: Follow `error.connectors.*`; signature status copy keys are defined by `ui` and are not part of this task.
- **master source**: `readDxt` in `apps/server/src/mcp/bundle/` (accepts 0.1 to 0.3).
- **Closed issue**: [connectors-mcpb-signature-status](../../../archive/issues/connectors-mcpb-signature-status.md), [connectors-mcpb-compat](../../../archive/issues/connectors-mcpb-compat.md).

### CN-4
**A2A bounded transport**

- **Purpose**: A single response and a single SSE event must not exceed 8 MiB decompressed.
- **Prerequisites**: CN-3 (`Cargo.lock` and `mcp_bundle.rs` are stable, avoiding lock file conflicts).
- **Files**: Modify `crates/connectors/src/a2a.rs`, `crates/connectors/tests/a2a.rs`, `crates/connectors/Cargo.toml`, root `Cargo.lock`.
- **Interfaces**: Add `BoundedA2aTransport`, implementing the public `a2a_client::Transport` (`a2a-client-lf` 0.3.0); `Transport` and `ServiceParams` are public, the SDK's `wire` module is private, and the wire formats of both bindings must be constructed locally. Add the `async-trait` dependency (version 0.1.92, matching the existing entry in `Cargo.lock`).
- **Steps**:
  1. Serialize JSON-RPC and REST requests locally using `a2a-lf` request and response types; read responses as streams, stopping reading as soon as the decompressed cumulative total exceeds 8 MiB.
  2. Read SSE by event boundaries, terminating the stream when a single event exceeds the limit.
  3. Overrun handling: when the task ID is known, query `GetTask` once; otherwise `ResultUnknown`, and send the user message only once.
  4. Keep the `reqwest::Client` that forbids redirects, disables the system proxy and does not retry automatically.
  5. Use the SDK's `JsonRpcTransport` and `RestTransport` requests to the same fake endpoint as wire-format comparison fixtures.
- **Caveats and pitfalls**: Compression bombs must be counted by decompressed bytes; `Cargo.toml` changes must sync the `connectors` dependency list in `Cargo.lock`, generated with `cargo metadata --no-deps --format-version 1` and re-checked with `--locked`; do not retry in the transport layer.
- **Tests**: `rejects_oversized_response_and_event` (oversized responses, oversized events, compression bombs, known and unknown task IDs, exactly one `GetTask`, the user message sent only once), `wire_format_matches_sdk_transports`.
- **Completion criteria**: The two cases pass in `cargo test -p connectors --locked --test integration a2a::`, `cargo metadata --locked --no-deps --format-version 1` exits 0, plus the common completion criteria.
- **Logging**: Overruns log `warn` (stable code, event sequence number, byte count), without content.
- **i18n**: Follow existing A2A error keys; no new keys.
- **master source**: The client reading logic in `apps/server/src/agent/remote/` and `packages/a2a` (the legacy implementation had no limits).
- **Closed issue**: [connectors-a2a-run-response-limit](../../../archive/issues/connectors-a2a-run-response-limit.md).

### CN-5
**Web egress: network modes, restricted downloads and plugin HTTP**

- **Purpose**: Implement `web_fetch.network`, `WebClient::download` and `WebClient::request`.
- **Prerequisites**: CN-2 (header values are uniformly `Secret`).
- **Files**: Modify `crates/connectors/src/web.rs`, `crates/connectors/tests/web.rs`.
- **Interfaces** (add `WebNetwork`, `FetchOptions::with_network`, `DownloadLimits`, `DownloadedFile`, `HttpRequest`, `HttpPolicy`, `HttpResponse`, `WebClient::{download, request}`; an incremental change whose consumers are APP-6, APP-8 and APP-9 of `app`).
- **Steps**:
  1. `WebNetwork::Direct` (default) keeps the proxy disabled and peer verification after connecting; `SystemProxy` uses the system proxy and applies only literal IP and host name rules (the suffixes and single labels listed in the specification), with the weaker guarantee documented.
  2. `download`: `DownloadLimits { max_bytes, https_only, accept }`, at most 5 redirects with validation repeated on every hop, and both `Content-Length` and streaming cumulative totals limited.
  3. `request`: the host list of `HttpPolicy` is checked on every hop, a redirect leaving the list fails, request and response bodies are limited, and the target must resolve to a public address.
  4. All three share address validation and the `network` setting.
  5. Verify the DeepSeek Search endpoint path, host name, authentication header and fields against the official documentation before implementation, and write the result into the module's open questions; do not write fixtures when they are inconsistent.
- **Caveats and pitfalls**: `198.18.0.0/15` (Fake-IP) is rejected in `direct` mode; `system_proxy` mode must not claim to prevent DNS rebinding; `request` must not follow hosts outside the list.
- **Tests**: `direct_mode_never_uses_system_proxy`, `system_proxy_mode_applies_literal_ip_and_hostname_rules`, `download_enforces_limits_and_https_only`, `request_enforces_host_list_and_redirect_exit`, plus the existing `fetch` cases.
- **Completion criteria**: The cases pass in `cargo test -p connectors --locked --test integration web::`, plus the common completion criteria.
- **Logging**: Record mode, stage, duration and stable code, without URLs or response content.
- **i18n**: Copy for the new `error.connectors.web_*` stable codes is defined by `ui`/`app`; this task only adds the stable codes.
- **master source**: `apps/server/src/utils/workspace/download.ts` (`downloadPublicFile`, including the DoH fallback for `198.18.0.0/15`, which the native version drops), `apps/server/src/agent/tools/web/`.
- **Closed issue**: [connectors-web-egress](../../../archive/issues/connectors-web-egress.md).

### CN-6
**MCP concurrent close and deadlines**

- **Purpose**: `McpClient::close` closes concurrently, with a total deadline equal to the earlier of the context deadline and 5 seconds.
- **Prerequisites**: CN-2.
- **Files**: Modify `crates/connectors/src/mcp.rs`, `crates/connectors/tests/mcp.rs`.
- **Interfaces**: `close` and `disconnect` start using `RequestContext`; no signature changes.
- **Steps**:
  1. Concurrently `shutdown` all connections with `FuturesUnordered` or `join_all`.
  2. Wait inside `tokio::time::timeout_at`; after the timeout, forcibly terminate the process trees of still-live connections.
  3. `CLEANUP_TIMEOUT` of a single connection no longer accumulates sequentially.
- **Caveats and pitfalls**: After forced termination, still wait for processes to exit to avoid zombies; timeouts must not panic.
- **Tests**: `close_runs_connections_concurrently_within_deadline` (using fake child processes that ignore termination signals, with a total duration within the deadline).
- **Completion criteria**: The cases pass, plus the common completion criteria.
- **Logging**: Timeout-forced termination logs `warn` (connection count, duration).
- **i18n**: None.
- **master source**: The client close logic in `apps/server/src/mcp/`.
- **Closed issue**: [connectors-close-deadline](../../../archive/issues/connectors-close-deadline.md).

### CN-7
**Browser: one process per owner, event-level popup policy, private profile directories**

- **Purpose**: Implement the mitigations for the CDP limit and the popup policy.
- **Prerequisites**: CN-1.
- **Files**: Modify `crates/connectors/src/browser.rs`, `crates/connectors/tests/browser.rs`.
- **Interfaces**: The public methods of `BrowserClient` are unchanged; add the stable error scenario `connectors.browser_busy` (process count); `BrowserClient::close_owner` reclaims the corresponding process.
- **Steps**:
  1. Change `RealBackend` from a single `BrowserSlot` to a per-owner process table, with at most 4 at once, returning `connectors.browser_busy` beyond that.
  2. Profile directories are created atomically with `DirBuilder` at 0700 under the injected private temporary root, and verified after creation.
  3. Each process subscribes to `Browser::event_listener::<EventTargetCreated>()` and enables `Fetch` checks on the popup as soon as the event arrives; keep tab polling as a compensating measure.
  4. The residual window (between target creation and `Fetch` enablement) and the lack of a CDP single-message limit are accepted risks kept in the specification.
- **Caveats and pitfalls**: Event handling tasks stop when the process is reclaimed; one owner's process crash must not affect others; the process limit of 4 is a pending value and must be confirmed before changing it.
- **Tests**: `owners_use_separate_processes`, `popup_policy_installs_on_target_created`, `profile_directory_is_private`; real browser cases are marked `#[ignore]`.
- **Completion criteria**: Non-ignored cases pass in `cargo test -p connectors --locked --test integration browser::`, plus the common completion criteria.
- **Logging**: Process startup, reclamation and limit hits log state, owner scope ID and duration, without paths or URLs.
- **i18n**: Follow `error.connectors.browser_busy`.
- **master source**: Browser session management in `apps/server/src/agent/tools/browser/` (the legacy version used a single browser); popup handling is new behavior.
- **Closed issue**: [connectors-browser-cdp-message-limit](../../../archive/issues/connectors-browser-cdp-message-limit.md), [connectors-browser-popup-first-navigation](../../../archive/issues/connectors-browser-popup-first-navigation.md), [connectors-browser-profile-temp](../../../archive/issues/connectors-browser-profile-temp.md) (connectors side).

### CN-8
**Portable stdio fake server and three-platform verification**

- **Purpose**: Remove the POSIX shell fake server and verify MCP child process trees and browser cleanup on three platforms.
- **Prerequisites**: CN-2, CN-7.
- **Files**: Modify `crates/connectors/tests/mcp.rs`, `crates/connectors/tests/browser.rs`.
- **Interfaces**: None.
- **Steps**:
  1. Add a `stdio_server_mode` test to `tests/mcp.rs`: when the environment variable `CONNECTORS_STDIO_SERVER=1` is set, enter a minimal JSON-RPC echo service loop; other tests start themselves as the fake MCP service with `std::env::current_exe()` plus the arguments `--exact mcp::stdio_server_mode --nocapture`.
  2. Replace all `/bin/sh` fake services; cover special-character argv, explicit environments, invalid working directories, stderr limits and process tree cleanup after cancellation.
  3. Run the acceptance commands on macOS, Windows and Linux and record a results table.
- **Caveats and pitfalls**: Test binary mode must return immediately when not in service mode; Windows paths contain spaces; browser verification requires locally installed Chrome/Chromium/Edge.
- **Tests / run** (fixture sources: the test binary itself and a local loopback page):
  - Commands: `cargo test -p connectors --locked --test integration mcp::`; `cargo test -p connectors --locked --test integration browser:: -- --ignored`.
  - Expected: all pass; after running, `ps`/Task Manager shows 0 leftover `connectors` test child processes and Chromium child processes.
  - Platforms: once each on macOS, Windows and Linux; write the results table (OS version, browser version, leftover process count) into the change description.
- **Completion criteria**: The commands above exit 0 on three platforms; `grep -n '/bin/sh' crates/connectors/tests/mcp.rs` has no output. Common completion criteria.
- **Logging**: None.
- **i18n**: None.
- **master source**: None (new verification).
- **Closed issue**: [connectors-mcp-stdio-test-server](../../../archive/issues/connectors-mcp-stdio-test-server.md), [connectors-cross-platform-verification](../../../issues/connectors-cross-platform-verification.md).

### CN-9
**Sanitized live service integration and replay fixtures**

- **Purpose**: Build replay tests from sanitized recordings of real MCP, A2A and search services.
- **Prerequisites**: CN-4, CN-5.
- **Files**: Create `crates/connectors/tests/{mcp,a2a,web}_replay.rs`, `crates/connectors/tests/fixtures/live/`.
- **Interfaces**: None.
- **Steps**:
  1. In an authorized isolated environment, use owned accounts to record separately: one public streaming HTTP MCP service, one public A2A team Card and stream, the DuckDuckGo HTML page, DeepSeek Search and Tavily (requiring user-provided API keys, invalidated or deleted immediately after recording).
  2. Sanitize: remove keys, accounts, personal data and identifiable hosts, preserving structure and status codes.
  3. Write replay tests providing local fake endpoints from the fixtures.
  4. Write back the DeepSeek open question as verified or reverted.
- **Caveats and pitfalls**: Keys are provided only through environment variables and never enter the repository; recordings must not contain `Authorization` or cookies.
- **Tests / run** (fixtures: `tests/fixtures/live/`; platform: macOS):
  - Commands: `cargo test -p connectors --locked --test mcp_replay --test a2a_replay --test web_replay`.
  - Expected: all pass, with one case each for 429, empty results and a challenge page.
- **Completion criteria**: The commands exit 0; manual integration records are attached to the change description; common completion criteria.
- **Logging**: None.
- **i18n**: None.
- **master source**: `apps/server/src/agent/tools/web/` (search service requests and parsing).
- **Closed issue**: [connectors-live-service-verification](../../../issues/connectors-live-service-verification.md).

### CN-10
**Page fetch TLS fixtures**

- **Purpose**: Verify peer addresses and certificate validation end to end over TLS connections.
- **Prerequisites**: CN-5.
- **Files**: Create `crates/connectors/tests/web_tls.rs`, `crates/connectors/tests/fixtures/tls/` (committed local CA and server certificate PEM), modify `crates/connectors/Cargo.toml` (add `tokio-rustls` and `rustls-pki-types` to dev-dependencies, with versions 0.26.6 and 1.16.0 matching existing entries in the root `Cargo.lock`), root `Cargo.lock`.
- **Interfaces**: None.
- **Steps**:
  1. Start a loopback TLS service with `tokio-rustls`, with certificates issued by the committed local CA.
  2. Make the test-constructed `WebClient` trust that CA, verifying allowed peers, wrong peers, certificate failures, the `direct` and `system_proxy` paths, and cancellation drain.
  3. Run on three platforms.
- **Caveats and pitfalls**: PEMs must be long-lived test certificates (with a sufficiently long validity), private keys are for testing only and must be marked in file names and descriptions; never commit real keys.
- **Tests / run** (fixtures: `tests/fixtures/tls/`):
  - Command: `cargo test -p connectors --locked --test integration web_tls::`.
  - Expected: all pass; platforms: macOS, Windows, Linux.
- **Completion criteria**: The command exits 0 on three platforms, `cargo metadata --locked --no-deps --format-version 1` exits 0, plus the common completion criteria.
- **Logging**: None.
- **i18n**: None.
- **master source**: None.
- **Closed issue**: [connectors-web-tls-verification](../../../issues/connectors-web-tls-verification.md).

## app

### APP-1
**app scaffolding and contract alignment**

- **Purpose**: Declare all public types, method stubs, adapter stubs and dependencies at once, so later tasks no longer modify shared files.
- **Prerequisites**: None.
- **Files**: Modify `crates/app/src/app.rs`, `crates/app/src/contracts.rs`, `crates/app/Cargo.toml`, root `Cargo.lock`; create `crates/app/src/{adapters,startup,directories,watcher,project_checks,operations,project_library,platform_entry,runtime,canvas_slot}.rs` and `crates/app/src/adapters/{connector_settings,connector_approvals,connector_tools,remote_team,browser_view,plugin_http,legacy_import,dialogs,file_manager,url_opener,project_export,project_clone,chat_image,session_store,attachment_store,skill_catalog,team_catalog,automation_store,clock,question_sink,execution_host,model_resolver,model_stream,run_admission,canvas_tools,tool_provider,task_checkpoint_sink,media_provider_plugin,file_cache,temporary_session,legacy_providers,media_checkpoint}.rs` (compilable stubs).
- **Interfaces**: All new types and methods listed in the specification's [public interface](../../architecture/modules/app.md#contracts), including `AppConfig::with_runtime`, `TaskHandle<T>`, `ApprovalRequest` (with `AgentCommand` and `AgentPatch` variants), `PendingApproval`, `ConnectorGrant`, the five ports of `PlatformPorts`, project library methods such as `create_project`, legacy route entry methods, the five connector methods, and `update_settings(expected, patch)`. All are additions or added parameters; the signature change of `update_settings` breaks existing callers (`tests/save_chain.rs` and `ui`).
- **Steps**:
  1. Move the state, startup and watching code out of `app.rs` into the stub files by responsibility, leaving only declarations and re-exports in `app.rs`; behavior is unchanged.
  2. Declare all public types; method bodies in stubs return `app.unavailable`-style errors, without comments.
  3. Add `connectors.workspace = true` to `Cargo.toml`, and add `futures` to dev-dependencies (version 0.3.34, matching the existing entry in the root `Cargo.lock`).
  4. Ensure `app` still does not depend on `gpui`, `ui` or `library/*`.
- **Caveats and pitfalls**: Move only, do not change behavior; update `tests/save_chain.rs` to the new signature within this task; complete the `tokio` features in `app`'s `Cargo.toml` as well (`rt-multi-thread` is used for dev).
- **Tests**: All existing `save_chain` tests pass; add the compile-time check `contracts_compile` (referencing all new types).
- **Completion criteria**: `cargo test -p app --locked --test save_chain` passes; `cargo metadata --locked --no-deps --format-version 1` exits 0; common completion criteria (crate `app`).
- **Logging**: No additions.
- **i18n**: None.
- **master source**: All routes in `apps/server/src/routes/` (for the method inventory, see the legacy route entry table of the app specification).
- **Closed issue**: [app-contract-alignment](../../../archive/issues/app-contract-alignment.md).

### APP-2
**Runtime bridging, canvas slots and snapshots**

- **Purpose**: Make `AppHandle` callable from non-Tokio executors, and make canvas commands no longer hold the global state lock.
- **Prerequisites**: APP-1.
- **Files**: Modify `crates/app/src/{runtime,canvas_slot,project,save}.rs`, create `crates/app/tests/runtime_bridge.rs`.
- **Interfaces**: `AppConfig::with_runtime` (declared by APP-1); `app.runtime_unavailable`; `CanvasSlot` is internal.
- **Steps**:
  1. `Shared` holds a `Handle`; `App::start` obtains `Handle::try_current()` and returns `app.runtime_unavailable` on failure.
  2. Async methods `runtime.spawn` and then wait on the `JoinHandle`; sync methods are O(1) and start no tasks; debounce timers are created inside runtime tasks.
  3. One `Arc<CanvasSlot>` per open canvas: `session` (`tokio::sync::Mutex`), `published` (`std::sync::Mutex<Arc<snapshot>>`), save channel; the lock order is slot first, then global.
  4. `canvas_view` and save snapshot reads use `published`, relying on the canvas `Arc<CanvasDocument>` snapshot.
- **Caveats and pitfalls**: `tokio::fs`, `spawn_blocking` and `tokio::time` panics outside the runtime too; do not `await` inside the global state lock or call canvas commands; this task cannot start before the canvas snapshot contract is delivered.
- **Tests**: `async_methods_work_outside_tokio` (`futures::executor::block_on`), `long_command_does_not_block_other_slots_or_subscribe`, `canvas_view_shares_published_snapshot` (`Arc::ptr_eq`); record command and view durations for 2k and 5k node canvases.
- **Completion criteria**: `cargo test -p app --locked --test integration runtime_bridge::` passes, plus the common completion criteria.
- **Logging**: A missing runtime logs only the stable code.
- **i18n**: New stable code `app.runtime_unavailable`, with copy defined by `ui`.
- **master source**: None (native runtime constraints).
- **Closed issue**: [app-runtime-bridge](../../../archive/issues/app-runtime-bridge.md), [app-canvas-lock-latency](../../../archive/issues/app-canvas-lock-latency.md).

### APP-3
**Startup order, directory resolution and logging degradation**

- **Purpose**: Logging failure does not block startup; the lock directory is resolved after logging starts; provide testable directory functions.
- **Prerequisites**: APP-1.
- **Files**: Modify `crates/app/src/{startup,directories}.rs`, create `crates/app/tests/{startup,directories}.rs`.
- **Interfaces**: `lock_directory(&DirectoryEnvironment)`, `startup_directory(&DirectoryEnvironment)`, with `DirectoryEnvironment` internal; error codes `app.lock_directory_unavailable`, `app.logging_unavailable`.
- **Steps**:
  1. Startup order: resolve the startup record directory, open the installation directory, `logging::init`, resolve the lock directory, read settings and restore projects, assemble modules.
  2. Logging failure: register the capability snapshot `app.logging_unavailable`, call `logging::record_startup_failure(startup_directory, app_version, error)` (file name and content specified by logging; write failures are only recorded in the snapshot).
  3. A lock directory failure only makes `open_project` return an error.
  4. For the three-platform path rules see [project opening and locking](../../architecture/modules/app.md#project-opening-and-locks).
- **Caveats and pitfalls**: `DirectoryEnvironment` is a value snapshot and functions do not read `std::env`; missing variables, empty values and relative paths all return errors; file content contains no paths.
- **Tests**: `lock_directory_per_platform`, `startup_directory_per_platform`, `logging_failure_degrades_and_writes_startup_file`, `lock_directory_failure_only_fails_open_project`.
- **Completion criteria**: `cargo test -p app --locked --test integration -- startup:: directories::` passes, plus the common completion criteria.
- **Logging**: Record degradation information once logging is available; when logging is unavailable, write only the startup failure file.
- **i18n**: Follow the stable codes.
- **master source**: `apps/desktop/src/index.ts` (data directory and startup flow).
- **Closed issue**: [app-startup-degrade](../../../archive/issues/app-startup-degrade.md), [app-lock-directory-platforms](../../../issues/app-lock-directory-platforms.md) (directory function part; three-platform contention is covered by APP-10).

### APP-4
**Watch scope and project root ancestor checks**

- **Purpose**: Path changes refresh only matching canvases; reject project roots that contain application directories.
- **Prerequisites**: APP-2.
- **Files**: Modify `crates/app/src/{watcher,project_checks}.rs`, create `crates/app/tests/project_scope.rs`.
- **Interfaces**: `app.project_contains_application_directory`, `app.project_in_installation`.
- **Steps**:
  1. `PathChanged` applies only to open canvases whose path is equal or below; changes under `.agent` and `assets` directory segments are ignored (except when an open canvas is inside them).
  2. Notifications with no matching canvas do not trigger reads; only rescan notifications check all.
  3. Path comparison follows filesystem case rules (using the identity and path of `WorkspaceRoot`).
  4. Reject when a project root is an ancestor of, or the same as, the installation, data, lock or startup record directories.
- **Caveats and pitfalls**: Compare symlinks by canonical path; macOS is case-insensitive by default.
- **Tests**: `agent_directory_changes_do_not_refresh_canvases`, `case_insensitive_paths_match`, `rescan_refreshes_all`, `ancestors_of_application_directories_are_rejected`.
- **Completion criteria**: `cargo test -p app --locked --test integration project_scope::` passes, plus the common completion criteria.
- **Logging**: Ignored and rejected cases log only counts and stable codes.
- **i18n**: New stable codes.
- **master source**: `apps/server/src/utils/workspace/index.ts` (rejecting installation directories).
- **Closed issue**: [app-watcher-refresh-scope](../../../archive/issues/app-watcher-refresh-scope.md), [app-project-location-ancestors](../../../archive/issues/app-project-location-ancestors.md).

### APP-5
**Project library operations and leaving projects**

- **Purpose**: Create, relocate and delete projects, optionally moving their folder to the system Trash, and coordinate in-flight operations when leaving a project.
- **Prerequisites**: APP-2.
- **Files**: Modify `crates/app/src/{project_library,project_checks,operations}.rs`, create `crates/app/tests/project_lifecycle.rs`; the Trash seam tests live in the `#[cfg(test)]` module of `crates/app/src/project_library.rs`.
- **Interfaces**: `create_project`, `relocate_project`, `forget_project`, `delete_project`, `close_project_discarding_unsaved`, `take_pending_agent_message`; error codes `app.project_not_empty`, `app.project_is_open`, `app.project_not_registered`, `app.project_not_openflow`, `app.project_trash_failed`, `app.project_is_home_directory`, `app.operation_in_progress`.
- **Steps**: Implement per [project library operations](../../architecture/modules/app.md#project-library-operations); the in-flight operation registry supports cancellation; closing waits up to 10 seconds, and non-cancellable writes continue to be awaited. Deletion without the Trash option only unregisters and keeps the files; with it, validate registration, symlinks, the open project, the home directory, the edit lease and the manifest, move the folder to the system Trash, and remove the registration only after the move succeeds. Tests observe the move through an injected seam instead of the real Trash.
- **Caveats and pitfalls**: A new empty canvas is created exclusively and leaves no file on failure; deletion without the Trash option does not delete files; a failed move keeps the registration; a missing folder only loses its registration; after discarding, new operations must still be refused until closed.
- **Tests**: `create_empty_non_empty_and_with_message`, `relocate_replaces_recent_entry`, `forget_keeps_files_and_rejects_open_project`, `delete_project_without_trash_keeps_files_and_removes_registration`, `delete_project_with_trash_moves_the_folder_and_removes_registration`, `trash_failure_keeps_the_project_registered`, `delete_project_refuses_the_open_project_before_trashing`, `delete_project_refuses_a_symlink`, `delete_project_refuses_a_folder_without_a_manifest`, `delete_project_removes_a_registration_whose_folder_is_gone`, `leave_waits_and_cancels_in_flight_operations`, `discard_then_close`.
- **Completion criteria**: `cargo test -p app --locked --test integration project_lifecycle::` and `cargo test -p app --locked --lib` pass, plus the common completion criteria.
- **Logging**: Creating, relocating, deleting, moving a folder to the Trash and closing log `info` (project scope ID), without paths.
- **i18n**: Copy for new stable codes is defined by `ui`.
- **master source**: `apps/web/src/pages/home/index.vue`, `apps/web/src/stores/workspace.ts`, `apps/web/src/pages/workspace/index.vue`.
- **Closed issue**: [app-project-lifecycle-coverage](../../../archive/issues/app-project-lifecycle-coverage.md).

### APP-6
**Legacy route entry points and platform ports**

- **Purpose**: Implement master's file, export, download and desktop entry points as `AppHandle` methods and `PlatformPorts` ports.
- **Prerequisites**: APP-2, CN-5, and the project export ZIP and file operation interfaces of workspace.
- **Files**: Modify `crates/app/src/platform_entry.rs`, `crates/app/src/adapters/{dialogs,file_manager,url_opener,project_export,project_clone,chat_image}.rs`, create `crates/app/tests/route_entrypoints.rs`.
- **Interfaces**: See the [legacy route entry](../../architecture/modules/app.md#legacy-route-entries) table of the app specification, including `SaveTarget`.
- **Steps**: Implement the mapping table row by row; cloning and chat images go through `WebClient::download`, and export goes through `workspace`; the save location authorizes one write only.
- **Caveats and pitfalls**: All paths go through `WorkspacePath` first; chat images are identified by magic bytes and SVG is rejected; clone directory naming follows the workspace specification.
- **Tests**: Success, out-of-bounds paths, cancellation and failure for each entry point; use local fake services and temporary directories.
- **Completion criteria**: `cargo test -p app --locked --test integration route_entrypoints::` passes, plus the common completion criteria.
- **Logging**: Task-level start and terminal states, without paths or URLs.
- **i18n**: Follow the stable codes.
- **master source**: `apps/server/src/routes/workspaces/**`, `apps/server/src/routes/desktop/**`, `apps/server/src/utils/workspace/{download,chatImages}.ts`.
- **Closed issue**: [app-master-route-entrypoints](../../../archive/issues/app-master-route-entrypoints.md), [app-connectors-boundary](../../../archive/issues/app-connectors-boundary.md) (download part; plugin HTTP is covered by APP-8).

### APP-7
**Connector settings and durable approval**

- **Purpose**: Reading connector settings, revisioned updates, durable approvals and approval registration.
- **Prerequisites**: APP-2, CN-2, CN-3, and `SettingsStore::revision` and `set_if` of workspace.
- **Files**: Modify `crates/app/src/adapters/{connector_settings,connector_approvals}.rs`, create `crates/app/tests/connectors_integration.rs`.
- **Interfaces**: `connector_settings`, `apply_connector_settings`, `start_connector_operation`, `connector_operation_result`; `ConnectorGrant`, `ApprovalRequest`, `PendingApproval`.
- **Steps**: Implement per [connector authorization and approval](../../architecture/modules/app.md#connector-grants-and-approvals); grant records are saved by `ApprovalDigest`, recomputed before dispatch and checked against the in-process revision; deleting a service deletes its grants too.
- **Caveats and pitfalls**: Reading settings and registering descriptions do not access the network or start processes; on conflict re-read instead of overwriting; `inspect`/`plan_install` are called in `spawn_blocking`.
- **Tests**: `starts_offline_with_inert_legacy_settings`, `rejects_stale_configuration_and_approval`, `persists_grant_by_digest_and_invalidates_on_change`, `round_trips_opaque_settings_without_connecting`.
- **Completion criteria**: `cargo test -p app --locked --test integration connectors_integration::` passes, plus the common completion criteria.
- **Logging**: Successful activation and disabling log `info`, conflicts log `warn`, containing only local IDs, counts and durations.
- **i18n**: Approval copy is defined by `ui`.
- **master source**: `apps/server/src/mcp/`, `apps/server/src/routes/settings/`.
- **Closed issue**: [app-connectors-integration](../../../archive/issues/app-connectors-integration.md) (settings and approval parts), [connectors-durable-approval](../../../archive/issues/connectors-durable-approval.md) (app side).

### APP-8
**Connector tools, remote teams, browser views and shutdown**

- **Purpose**: Connect connectors to Agent tools, the remote team port, browser views, project switching and exit.
- **Prerequisites**: APP-7, CN-5, CN-6, CN-7, and the per-run `ToolProvider` and remote team port of `agent`.
- **Files**: Modify `crates/app/src/adapters/{connector_tools,remote_team,browser_view,plugin_http}.rs`, create `crates/app/tests/connectors_tools.rs`.
- **Interfaces**: `watch_connector_browser`, the connector part of `ToolProvider`, plugin `HostServices` HTTP.
- **Steps**: Generate `mcp_` tool names; add the three resource tools `list_mcp_resources`, `list_mcp_resource_templates` and `read_mcp_resource`, called through `McpConnection::{list_resources,list_resource_templates,read_resource}`, visible only for enabled and approved services; fix approvals and connection revisions per run; stop dispatch after `agent.tool_result_unknown`; revoke the browser view before delivering queued frames; project switching calls `close_owner`, and exit calls `McpClient::close` and `BrowserClient::shutdown`; browser profile directories use the `workspace` private temporary root; plugin HTTP goes through `WebClient::request` with hosts from the manifest `network`.
- **Caveats and pitfalls**: A single service failure must not unregister other services; re-check the project, run and connection revision before delayed delivery.
- **Tests**: `registers_only_authorized_current_revision_tools`, `projects_agent_results_without_credentials`, `closes_project_scoped_browser_on_switch`, `revokes_browser_view_before_delivering_queued_frames`, `stops_tool_dispatch_on_unknown_remote_result`, `plugin_http_restricted_to_manifest_hosts`.
- **Completion criteria**: `cargo test -p app --locked --test integration -- connectors_tools:: connectors_integration::` passes, plus the common completion criteria.
- **Logging**: State changes of the browser and connections log `info`, degradations log `warn`.
- **i18n**: Follow `state.connectors.browser.<state>`.
- **master source**: `apps/server/src/agent/tools/`, `apps/server/src/agent/remote/`.
- **Closed issue**: [app-connectors-integration](../../../archive/issues/app-connectors-integration.md) (tool part), [app-connectors-boundary](../../../archive/issues/app-connectors-boundary.md) (plugin HTTP part), [connectors-browser-profile-temp](../../../archive/issues/connectors-browser-profile-temp.md) (app side), [app-agent-port-integration](../../../archive/issues/app-agent-port-integration.md) (ports outside the connector part are completed by [app work order I2](../tasks/app.md#i2-assemble-agent-sessions-and-tools)).

### APP-9
**Legacy connector settings import**

- **Purpose**: Import legacy connector settings once after user confirmation.
- **Prerequisites**: APP-7, CN-2.
- **Files**: Modify `crates/app/src/adapters/legacy_import.rs`, create `crates/app/tests/legacy_import.rs` and `crates/app/tests/fixtures/legacy-connectors.json` (sanitized).
- **Interfaces**: `ConnectorOperation::ImportLegacySettings`, `LegacyImportReport`, `RemoveLegacyBundleDirectory`.
- **Steps**: Implement per the mapping table in [legacy connector settings import](../../architecture/modules/app.md#legacy-connector-settings-import); submit with a single `set_if`, keep legacy keys, write the completion marker last, and deduplicate repeated executions.
- **Caveats and pitfalls**: All services are imported disabled, with empty approvals; `sse` entries are skipped and reported; remote teams re-fetch the Agent Card, and failures stay disabled.
- **Tests**: `imports_legacy_settings_with_report` (assert the mapping table row by row, legacy keys preserved, repeated imports deduplicated).
- **Completion criteria**: `cargo test -p app --locked --test integration legacy_import::` passes, plus the common completion criteria.
- **Logging**: Record imported and skipped counts.
- **i18n**: Copy keys for report reasons are defined by `ui`.
- **master source**: `apps/server/src/utils/conf/index.ts` (settings root keys), `apps/server/src/mcp/`.
- **Closed issue**: [app-legacy-connector-import](../../../archive/issues/app-legacy-connector-import.md).

### APP-10
**Three-platform project lock contention verification**

- **Purpose**: Verify two processes contending for the same project on macOS, Windows and Linux.
- **Prerequisites**: APP-3, APP-5, and the workspace lease implementation.
- **Files**: Create `crates/app/tests/lock_contention.rs`.
- **Interfaces**: None.
- **Steps**: The test starts itself as a subprocess with `std::env::current_exe()`; two processes `open_project` the same temporary project at the same time, one succeeds and the other gets a lease conflict error, and after finishing the lock can be acquired again.
- **Caveats and pitfalls**: Use unique temporary directories and independent `HOME`/`LOCALAPPDATA`/`XDG_STATE_HOME` to avoid polluting real lock directories.
- **Tests / run** (fixtures: temporary project directories; platforms: three platforms, once each):
  - Command: `cargo test -p app --locked --test integration lock_contention::`.
  - Expected: exactly one process succeeds; after exit the lock directory has no leftover holders.
- **Completion criteria**: The command exits 0 on three platforms and results are recorded in the change description; common completion criteria.
- **Logging**: None.
- **i18n**: None.
- **master source**: None (new verification).
- **Closed issue**: [app-lock-directory-platforms](../../../issues/app-lock-directory-platforms.md) (contention verification part).

### APP-11
**App-side supplemental adaptation for the new ports of providers and Agent**

- **Purpose**　I2 and I3 of the `app` work order already assemble sessions, tools and media tasks; this task adds the adaptations introduced by the revised design that I2/I3 do not cover: file upload caching, temporary sessions, legacy provider inventory, legacy checkpoint blob restoration, and price and balance caching.
- **Prerequisites**　APP-1 (stub files), APP-2, AG-9, PRV-2, PRV-3.
- **Files**　Fill the scaffolding stubs `crates/app/src/adapters/{file_cache,temporary_session,legacy_providers,media_checkpoint}.rs`, create `crates/app/tests/agent_providers_ports.rs`. Do not modify shared files.
- **Interfaces**　Implement `providers::FileCache` (a persisted cache; for keys and expiry see the [providers specification](../../architecture/modules/providers.md)); the private directory and `AssistantPort` adaptation needed by `agent`'s `create_temporary`, `run_temporary`, `control_temporary` and `submit_client_tool_result`; the legacy TS provider inventory (file names, IDs, SHA-256s, configuration keys; deletion requires per-file confirmation); restoring legacy `media<sha>.bin` (at most 140 MiB) into task data before recovery; the price cache (500 entries, 30 seconds, 5 seconds for failures) and balance snapshots.
- **Steps**
  1. `file_cache.rs`: write uploaded file IDs into a cache file managed by `workspace` under the application data directory, with expiry per the providers specification.
  2. `temporary_session.rs`: create and delete private directories for temporary sessions (through the `workspace` private temporary root), calling `agent`'s temporary session API.
  3. `legacy_providers.rs`: list only, with a deletion entry point; deletion requires the caller's per-file confirmation; do not parse TypeScript source.
  4. `media_checkpoint.rs`: when merging checkpoints, `files` follow the stored value; when the identity changes, still hand the checkpoint to `resume`; restore legacy blobs.
- **Caveats and pitfalls**　All disk writes go through `workspace`; caches store no secrets; deleting user files requires explicit confirmation for that file.
- **Tests**　`tests/agent_providers_ports.rs`: use fake providers to verify cache hits and expiry, temporary session directory creation and cleanup, the inventory containing no source content, blob restoration and the size limit, and price cache hits and failure caching.
- **Completion criteria**　`cargo test -p app --locked --test integration agent_providers_ports::` passes, plus the common acceptance commands.
- **Logging**　Events are registered in LOG-9: cache hits and misses, blob restoration, inventory generation, with fields containing only IDs, sizes and counts; do not log paths beyond file names or content. **i18n**　`ui` provides keys for the inventory and deletion confirmation.
- **master source**　`master:apps/server/src/utils/ai/files.ts`, `master:apps/server/src/utils/media/tasks.ts` (`prepareBlobs`/`restoreBlobs`), `master:apps/server/src/utils/singleAgent/index.ts`.
- **Closed issue**　[providers-files-upload](../../../archive/issues/providers-files-upload.md), [agent-temporary-session](../../../archive/issues/agent-temporary-session.md), [providers-legacy-typescript-migration](../../../archive/issues/providers-legacy-typescript-migration.md) (app-side part), [providers-legacy-checkpoint](../../../archive/issues/providers-legacy-checkpoint.md) (app-side part).

## 7. Final acceptance

~~~sh
cargo fmt --check
cargo build --workspace --locked
cargo clippy --workspace --locked --all-targets -- --deny warnings
cargo test --workspace --locked
cargo metadata --locked --no-deps --format-version 1
git diff --check
~~~

All commands exit 0. Dependency graph check: the only edge between business crates is `agent → providers`; `app` does not depend on `gpui`, `ui` or `library/*`; the internal dependencies of `providers`, `workspace`, `canvas`, `connectors` and `logging` are only `logging` and `types`.

Completion criteria mapping (see [migration rules](../AGENTS.md#completion-conditions-delivered-in-isolation)):

| Completion criterion | Proof |
|---|---|
| Contracts match the code | The interface section of each module's wave 1 task compared item by item with the module specification; the vocabulary tests of LOG-9 |
| fmt, clippy, test | The commands in each task's completion criteria |
| Acceptance items and legacy data round-trips | The wave 4 fixture tasks: WS-10, CV-8, PRV-6, PRV-8, CN-9, APP-9 |
| Dependency edges | The dependency graph check in this section |
| Cancellation, failure and progress paths | The cancellation and failure cases in each task's tests section, CN-8 |
| Open questions listed truthfully | The open questions sections of the module specifications |
| Scope check | Tasks introduce no servers, tenants or required external services |

## 8. Open questions

- GPUI input-to-paint latency needs a measurement task provided by the `ui` work order; the corresponding part of `logging-performance` data can be archived only after it is written into module specification acceptance (see LOG-7).
- The remaining design questions (Windows ACL and exclusive publication primitives, whether plugins can access local or internal addresses, the browser process limit, the default data directory location, the temporary session owner identifier, the location of recovery copies, the first-batch built-in provider model scope, and the Cf character ranges of `types`) are in the "open questions" sections of each module specification, are decided by the project owner, and are not decided by implementers.
