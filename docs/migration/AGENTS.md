# AGENTS.md — Native migration (`rust` branch)

Applies to the Rust + GPUI rewrite of Openflow. This file applies to everything under `docs/migration/` and to all migration code on the `rust` branch. The repository root `AGENTS.md` (Rust style, testing, build commands) and the documentation rules in [`../AGENTS.md`](../AGENTS.md) apply as well; this file only adds migration-specific rules.

Documents, in reading order:

1. [`MIGRATION_PLAN.md`](MIGRATION_PLAN.md): goals, scope, dependency choices, acceptance, phases. Read it once before starting.
2. [`modules/<name>.md`](../architecture/modules/): the specification of a single module: responsibilities, contracts, master reference, acceptance. This is your task brief.
3. This file: how modules are built, verified and delivered.

## Scope

The migration target is a desktop application. Its process owns the UI, business logic and authoritative state; the child processes it starts (media tools, browsers, isolated executors) are tools, not separately deployed components. Do not design, build or write migration documents or tasks for any other deployment shape, and do not leave interfaces for one: no server layer, background daemon, local API server, web or mobile client, separately released headless or CLI product, or hosted product backend.

* **Single local user.** No Openflow account, tenant, organization, role, quota, billing, hosted storage or admin console. New code and formats do not define tenant identity or Openflow account fields.
* **No required external services except model providers.** Startup, opening a project, editing and saving work without network access. Model features use the model provider the user chooses or a local model. User-configured outbound features (MCP, A2A, external browser, web search), model downloads and update checks may call external services; failure of any of them is confined to that feature and never blocks the core path.
* **No hidden extension.** When requirements do not specify something, choose the smallest design that satisfies the module contract and these boundaries. Do not abstract for a second production backend, transport or deployment shape that does not exist. If a design seems to need a server, another deployment shape, tenants, or a required external service other than a model provider, it is out of scope: delete it, or record it as an open question, and do not add hooks for it.

A change passes the scope check when it satisfies all of the following:

1. The code lives inside the desktop application, or inside a child process supervised by the application.
2. It serves a single local user and introduces no tenant identity.
3. Startup, opening a project, editing or saving does not require an external service.

## Reference branch

* `master` is the previous TypeScript/Vue version. It is the source of truth for **old behavior and data formats**, and it is **read-only**: never modify it from this branch, and never copy TS code into a Rust crate.
* Read it with `git show master:<path>` or in a separate worktree. Each module document lists the relevant paths under "master reference". Read those files in full before designing the module; that list was built from directory names only, without reading every file.
* When a migration document's description of old behavior differs from `master`, `master` wins and the document is corrected; for an intentional change to old behavior, state the change and the reason.
* The compatibility scope and feature coverage rules for module design are in [`../architecture/AGENTS.md`](../architecture/AGENTS.md#compatibility-and-coverage).

## Hard constraints

* The delivered application has no JavaScript runtime (Bun, Node, WebView). No local HTTP listener. No Express-style routing: every former HTTP route becomes an in-process Rust call.
* Inbound MCP / A2A servers are not migrated. Outbound clients are.
* Plugin UI is a **declarative description** rendered by the host with GPUI. Plugins do not draw UI themselves.
* Open only semantic projects and version 2 canvases. Refuse legacy projects and canvases before any write. Offer the built-in AI migration guide for a legacy project, with read-only authorization for the legacy source and write authorization for a separate new project. Legacy project settings, sessions, and task records remain outside normal project loading. Global settings and supported independent data formats follow their owning modules' compatibility rules. See the compatibility and acceptance criteria in `MIGRATION_PLAN.md` §4.
* Every disk write of user data goes through the `workspace` module (atomic overwrite, exclusive create, root and symlink checks). Other crates only receive and return bytes or values. There are two exceptions: `logging` writes its own append-only log files and diagnostic bundle in the given log directory; sandbox child processes started by `agent` write the project directory per the [agent specification](../architecture/modules/agent.md#command-execution-and-sandbox), while `agent` itself still does not write to disk, and patch-style writes go through the file port implemented by `app`.
* Never delete user data, online storage objects or database records without explicit, operation-specific confirmation.
* Dependency choices follow `MIGRATION_PLAN.md` §3. To use a different crate, first check stars, recent activity, license and platform support, then update §3 in the same change.

## Workspace layout and dependency rules

```
crates/<name>/     business modules (one crate per module)
library/<name>/    in-house general-purpose packages
```

Workspace members are `crates/*` and `library/*`. Crate names carry no `openflow-` prefix.

1. **Business crates never depend on each other.** Apart from `types` and the `library/` packages, every crate depends on `logging` and emits its logs through it. The other permitted internal dependencies are `types`, packages under `library/`, and the single edge `agent → providers`.
2. **Only `app` and `ui` depend on business crates.** `app` is the headless composition root (state, assembly, port adapters); `ui` holds the GPUI views and the executable.
3. **Business crates do not depend on GPUI** and hold no window or view state. Widget packages under `library/` may depend on `gpui`; pure algorithm packages must not.
4. **Collaboration goes through ports, not direct calls.** A consumer defines the trait or command data in its own crate; `app` implements it and injects it at startup. Examples:
   * Agent edits the canvas: the agent emits a tool call, the canvas tool registered by `app` converts the arguments into a `CanvasCommand`, the canvas applies it and records undo, and `ui` refreshes. `agent` does not know the canvas exists.
   * Save: `ui` triggers a save, `app` obtains the bytes serialized by `canvas` and hands them to `workspace` for an atomic write; on failure `app` keeps the unsaved content and tells `ui`.
   * Generate media: `app` calls `providers`, hands the result bytes to `workspace`, then tells `canvas` to update the node.
5. **Business crates do not produce UI strings.** They return typed errors and events; all text and localization live in `ui`.
6. **`library/` packages** must still make sense after removing every Openflow name, data format and product concept. They must not depend on any crate under `crates/` or on `types`; they define the types they need and `app` converts them. Old data formats stay in business crates. Adding a library package requires stating the reason in `MIGRATION_PLAN.md` §2 (which mainstream implementation is missing).
7. To add a dependency edge between workspace crates, first update the affected module documents and `MIGRATION_PLAN.md` §2. CI checks the dependency graph with `cargo metadata`.

## Logging

`logging` is P0 and is delivered first. Logs are stored in a local SQLite database, retained 7 days by default (see [`../architecture/modules/logging.md`](../architecture/modules/logging.md)). Apart from `types` and the `library/` packages, every crate depends on `logging` and uses the macros it re-exports (`logging::info!`, `logging::warn!`, and so on); committed code never uses `println!`, `eprintln!` or `dbg!`, and never depends on `tracing` directly. `library/` packages must not depend on `logging`; they use `tracing` directly, and their events are collected the same way. Files copied from upstream (see [crates/AGENTS.md](../../crates/AGENTS.md#copied-upstream-code)) also use `tracing` directly; their events are not registered in the vocabulary, and per the vocabulary rules only permitted fields are kept.

* Use structured fields, not formatted strings: `tracing::info!(task_id = %id, duration_ms, "export finished")`. The default target is the crate name; do not override it.
* Levels: `error` = user-visible failure or data at risk; `warn` = recovered or degraded; `info` = lifecycle (project open/save, task start/end/cancel, application start/exit); `debug` = developer-facing diagnostics; `trace` = high-frequency events. Per-frame, per-drag, per-token and per-chunk events are at most `trace`.
* Open a span for every task, session or run, carrying its ID, so concurrent work can be distinguished.
* At `info` and above, never log secrets (API keys, tokens, authorization headers, cookies) or user content (prompts, replies, document text, file contents, full paths outside the workspace root). Log IDs, sizes, counts and durations instead. Wrap secrets with `logging::Secret`; `logging` also redacts by known field names and secret-like values as a second line of defense.
* Errors crossing module boundaries keep their causal chain; log an error once, where it is handled, not at every layer it passes through. When logging an `AppError`, use the fields `error.code`, `error.id` and `error.causes`; never log its `external_message`, and log its `source` only at `debug`.
* Logging never blocks the UI thread and never makes the operation it describes fail.

## One module, one agent

* One agent owns one module. Modify only your crate, your `modules/<name>.md`, and fixtures under the crate's `tests/`. Do not modify other modules' code or documents; propose a contract change instead (see below).
* A module document or work order that fails the scope check is corrected before implementation.
* Every module must build, test, lint and be reviewable on its own: `cargo build -p <name>`, `cargo test -p <name>`, `cargo clippy -p <name> --all-targets -- --deny warnings`.
* Keep the module document current; it changes together with the code.

## Contract first

A module's **contract** is the public API other modules see: public types, traits, commands, events, errors, data formats. Other modules and `app` code are written against the contract, not the implementation.

* Write the contract in the module document ("Contracts") before the implementation. It is what every consumer writes code against.
* Once code exists, the crate's public items must match the document; put them in `src/contracts.rs` and re-export them from the library root so the public surface is easy to review.
* Contracts use plain data (`serde` types, enums, traits). No GPUI types at the boundary, and no `anyhow::Error`: use typed errors with stable variants. Failures reaching `ui`, task events, persistent checkpoints or plugins are `types::AppError`; each crate converts its own typed errors into that type, and `app` converts errors from crates without a `types` dependency (such as `logging`). Long-running work returns a task with progress events, cancellation and a result (shapes shared through `types`).
* **Changing a contract** is a separate change that updates the module document and every affected consumer, and states what breaks. Prefer incremental changes (`#[non_exhaustive]` enums and structs, new methods with defaults).
* When a consumer needs something the contract does not have, write the port it wants in its own crate and ask `app` to adapt it; do not access another crate directly.
* Develop against the contract with fakes: a consumer's tests use in-crate fakes of its ports, not the real provider crate.

## Completion conditions (delivered in isolation)

A module is delivered when all of the following hold, without needing code from any other module:

1. The contract in the module document matches the code.
2. `cargo fmt --check`, `cargo clippy -p <name> --all-targets -- --deny warnings` and `cargo test -p <name>` pass.
3. The module passes its acceptance cases, including supported-format round trips and behavior comparisons against `master`. Modules at the project boundary verify zero-write legacy refusal and the recorded AI migration using sanitized fixtures.
4. Dependency edges follow the rules above.
5. Cancellation, failure and progress paths are covered, not only the success path.
6. The module document honestly lists the remaining open questions; known gaps are recorded only in `issues/`, not duplicated in module documents and work orders; skipped tests are explained.
7. It passes the scope check in this file.

`app` and `ui` are delivered the same way; their integration tests use fakes first, then the real modules.

## Not migrated

Do not port or design: server, web and mobile deployment shapes, or the old web UI as a product interface; cloud community features; the online plugin marketplace; multi-tenant features (admin, gateway, billing) and their code (`apps/server/src/utils/multiTenant/`, `routes/multiTenant/`, `packages/multiTenant/`, `apps/web/src/pages/multiTenant/`, `apps/web/src/stores/multiTenant.ts`); or the Express HTTP shell (`apps/server/src/app.ts`, `core.ts`, `router.ts`, and the route wrappers in `routes/`). Behavior and business logic behind server routes and web views are migrated only as desktop behavior, along the paths the module documents specify.

## Known gaps

Capability defects, unimplemented paths or unverified behavior found during design and implementation are recorded in `../../issues/<module>-<slug>.md`, following [`../../issues/AGENTS.md`](../../issues/AGENTS.md), and the `../../issues/README.md` index is updated. `issues/` is the only entry point for known gaps: module documents and work orders do not record defects and do not keep gap summaries or sections; each issue's "Related" must link the corresponding module document and work order. Do not use code comments, TODOs, `shortcut:` or session notes in place of a gap file; when fixing, fix it in one pass per the rules in `issues/AGENTS.md` and move the file into `archive/issues/`.

## Documentation conventions

* `MIGRATION_PLAN.md` holds decisions and rationale. Module documents hold each module's specification. This file holds rules. Do not repeat content across them; link instead.
* Write for a reader who has not seen your session: no conversation or iteration history in documents or comments.
* Numbers in documents (stars, download counts, versions) are dated; recheck before depending on them.
