# AGENTS.md — Native migration (`rust` branch)

Rules for agents working on the Rust + GPUI rewrite of Openflow. This file applies to everything under
`docs/migration/` and to all migration code on the `rust` branch. The repository root `AGENTS.md`
(Rust style, testing, build commands) and the docs-wide rules in [`../AGENTS.md`](../AGENTS.md) apply as
well; this file only adds migration-specific rules.

Documents, in reading order:

1. [`MIGRATION_PLAN.md`](MIGRATION_PLAN.md): goals, scope, dependency choices, acceptance, phases. Read it once before starting.
2. [`modules/<name>.md`](modules/): the spec for one module: responsibility, contracts, master references, acceptance. This is your task brief.
3. This file: how modules are built, verified and delivered.

## Scope

The migration target is one desktop application. Its process owns the UI, business logic and authoritative
state; subprocesses it starts (media tools, a browser, isolated executors) are tools, not separately
deployed components. Do not design, build or write migration docs or tasks for any other deployment form,
and do not leave an interface for one: no server tier, background daemon, local API server, web or mobile
client, separately shipped headless or CLI product, or hosted product backend.

* **One local user.** There are no Openflow accounts, tenants, organizations, roles, quotas, billing,
  hosted storage or management console. New code and formats define no tenant identity or Openflow
  account fields.
* **No external service is required except model providers.** Startup, project opening, editing and saving
  work without network access. Model features use a model provider or local model the user selects.
  Outbound features the user configures (MCP, A2A, external browser, web search), model downloads and
  update checks may call external services; failure of any of these is contained to its feature and never
  blocks the core paths.
* **No hidden expansion.** When a requirement is not specified, choose the smallest design that satisfies
  the module contract and these boundaries. Do not abstract over a second production backend, transport or
  deployment form that does not exist. If a design seems to need a server, another deployment form, a
  tenant or a required external service other than a model provider, it is out of scope: cut it or record
  it as an open question, and do not add a hook for it.

A change passes the scope check when all are true:

1. Its code stays inside the desktop app or a subprocess the app supervises.
2. It serves one local user and introduces no tenant identity.
3. It does not require an external service for startup, project opening, editing or saving.

## Reference branch

* `master` is the previous TypeScript/Vue version. It is the source of truth for **behavior and data formats**, and is **read-only**: never change it from this branch and never copy TS code into Rust crates.
* Read it with `git show master:<path>` or a separate worktree. Each module doc lists the relevant paths under "master 参考". Read those files fully before designing the module; the list was built from directory names, not from reading every file.
* When `master` and a doc disagree about behavior, `master` wins; fix the doc.

## Hard constraints

* No JavaScript runtime (Bun, Node, WebView) in the shipped app. No local HTTP listener. No Express-style routes: every former HTTP route becomes an in-process Rust call.
* Inbound MCP / A2A servers are not migrated. Outbound clients are.
* Plugin UI is a **declarative description** rendered by the host with GPUI. Plugins do not draw UI themselves.
* Existing user data must open in place and round-trip: keep unknown fields, node IDs, ports, group coordinates, relative asset paths, settings and conversation history. Details and acceptance in `MIGRATION_PLAN.md` §4.
* Fields from out-of-scope features in old data are opaque: keep them only where the owning module's round-trip rules require it, and never act on, extend or surface them as product features.
* Every disk write of user data goes through the `workspace` module (atomic overwrite, exclusive create, root and symlink checks). Other crates take and return bytes or values. The single exception is `logging`, which writes its own append-only log files and diagnostics bundles in the log directory it is given.
* Never delete user data, online storage objects or database records without explicit, operation-specific confirmation.
* Dependency choices follow `MIGRATION_PLAN.md` §3. To use a different crate, check stars, recent activity, license and platform support first, then update §3 in the same change.

## Workspace layout and dependency rules

```
crates/<name>/     business modules (one crate each)
library/<name>/    self-developed general-purpose packages
```

Workspace members are `crates/*` and `library/*`. Crate names have no `openflow-` prefix.

1. **Business crates never depend on each other.** Every crate except `types` and the `library/` packages depends on `logging` and emits logs through it. The other allowed internal dependencies are `types`, packages under `library/`, and the single edge `agent → providers`.
2. **Only `app` and `ui` depend on business crates.** `app` is the headless composition root (state, wiring, port adapters); `ui` holds the GPUI views and the executable.
3. **Business crates do not depend on GPUI** and hold no window or view state. `library/` widget packages may depend on `gpui`; pure algorithm packages must not.
4. **Collaboration goes through ports, not direct calls.** The consumer defines a trait or command data in its own crate; `app` implements it and injects it at startup. Examples:
   * Agent edits the canvas: agent emits a tool call, a canvas tool registered by `app` converts the arguments into a `CanvasCommand`, the canvas applies it and records undo, `ui` refreshes. `agent` does not know the canvas exists.
   * Save: `ui` triggers save, `app` takes the bytes serialized by `canvas` and hands them to `workspace` for an atomic write; on failure `app` keeps the unsaved content and tells `ui`.
   * Generate media: `app` calls `providers`, hands the result bytes to `workspace`, then tells `canvas` to update the node.
5. **Business crates produce no UI strings.** They return typed errors and events; all text and localization live in `ui`.
6. **`library/` packages** must still make sense with every Openflow name, data format and product concept removed. They must not depend on any crate under `crates/` or on `types`; define the types you need and let `app` convert. Old data formats stay in business crates. A new library package needs a written reason (which mainstream implementation is missing) in `MIGRATION_PLAN.md` §2.
7. Adding a dependency edge between workspace crates requires editing the affected module docs and `MIGRATION_PLAN.md` §2 first. CI checks the graph with `cargo metadata`.

## Logging

`logging` is P0 and is delivered first. Logs are stored in a local SQLite database and kept for 7 days by default (see [`modules/logging.md`](modules/logging.md)). Every crate except `types` and `library/` depends on `logging` and uses the macros it re-exports (`logging::info!`, `logging::warn!`, ...); never `println!`, `eprintln!` or `dbg!` in committed code, and do not depend on `tracing` directly. `library/` packages may not depend on `logging`; they use `tracing` directly and the events are captured all the same.

* Use structured fields, not formatted strings: `tracing::info!(task_id = %id, duration_ms, "export finished")`. The default target is the crate name; do not override it.
* Levels: `error` = a user-visible failure or data at risk; `warn` = recovered or degraded; `info` = lifecycle (project open/save, task start/finish/cancel, app start/exit); `debug` = diagnostics for developers; `trace` = high-frequency events. Per-frame, per-drag, per-token and per-chunk events are `trace` at most.
* Open a span for every task, session or run, carrying its ID, so concurrent work can be told apart.
* Never log secrets (API keys, tokens, authorization headers, cookies) or user content (prompts, replies, document text, file contents, full paths outside the workspace root) at `info` or above. Log IDs, sizes, counts and durations instead. Wrap secrets in `logging::Secret`; `logging` also redacts known field names and key-like values as a second line of defense.
* Errors that cross a module boundary keep their cause chain; log an error once, where it is handled, not at every layer it passes through. Log an `AppError` with the fields `error.code`, `error.id` and `error.causes`; never log its `external_message`, and log its `source` at `debug` only.
* Logging must never block the UI thread or fail the operation it describes.

## One module, one agent

* One agent owns one module. Change only your crate, your `modules/<name>.md`, and fixtures under your crate's `tests/`. Do not edit another module's code or doc; raise a contract change instead (below).
* A module doc or task breakdown that fails the scope check is corrected before implementation.
* Each module must build, test, lint and be reviewable on its own: `cargo build -p <name>`, `cargo test -p <name>`, `cargo clippy -p <name> --all-targets -- --deny warnings`.
* Keep the module doc current; it and the code change together.

## Contracts first

A module's **contract** is its public API as seen by other modules: public types, traits, commands, events, errors, data formats. Other modules and `app` code against the contract, not the implementation.

* Write the contract in the module doc ("契约") before writing the implementation. It is the reference every consumer codes against.
* Once code exists, the crate's public items must match the doc; keep them in `src/contracts.rs` re-exported from the library root, so the surface is easy to review.
* Contracts use plain data (`serde` types, enums, traits). No GPUI types, no `anyhow::Error` across the boundary: use typed errors with stable variants. A failure that reaches `ui`, a task event, a persisted checkpoint or a plugin is a `types::AppError`; each crate converts its own typed errors into it, and `app` converts the errors of crates without a `types` dependency such as `logging`. Long-running work returns a task with progress events, cancellation and a result (shapes shared through `types`).
* **Changing a contract** is a separate change that updates the module doc and every consumer affected, and says what breaks. Prefer additive changes (`#[non_exhaustive]` enums and structs, new methods with defaults).
* A consumer that needs something not in the contract writes the port it wants in its own crate and asks `app` to adapt; it does not reach into another crate.
* Develop against contracts with fakes: a consumer's tests use in-crate fake implementations of its ports, not the real provider crate.

## Definition of done (independent delivery)

A module is delivered when all of the following hold, without needing any other module's code:

1. The contract in the module doc matches the code.
2. `cargo fmt --check`, `cargo clippy -p <name> --all-targets -- --deny warnings`, `cargo test -p <name>` pass.
3. Acceptance items listed in the module doc pass, including old-data round trips where the module reads or writes user data (fixtures are copies from real projects under `tests/fixtures/`, no secrets or personal data) and behavior comparisons with `master`.
4. Its dependency edges match the rules above.
5. Cancellation, failure and progress paths are covered, not just the success path.
6. The module doc lists remaining open questions and known gaps honestly; skipped tests are explained.
7. The scope check in this file passes.

`app` and `ui` are delivered the same way; their integration tests use fakes first and real modules afterwards.

## Not migrated

Do not port or design for: the server, web and mobile deployment forms or the old web UI as a product surface, cloud community features, the online plugin marketplace, multi-tenant features (admin, gateway, billing) and code (`apps/server/src/utils/multiTenant/`, `routes/multiTenant/`, `packages/multiTenant/`, `apps/web/src/pages/multiTenant/`, `apps/web/src/stores/multiTenant.ts`), or the Express HTTP shell (`apps/server/src/app.ts`, `core.ts`, `router.ts`, and the route wrappers in `routes/`). The behavior and business logic behind server routes and web views are migrated only as desktop behavior, at the paths the module docs name.

## Doc hygiene

* `MIGRATION_PLAN.md` holds decisions and the why. Module docs hold per-module specs. This file holds rules. Do not duplicate content between them; link instead.
* Write for a reader who has not seen your session: no conversation or iteration history in docs or comments.
* Numbers (stars, downloads, versions) in docs are dated; re-check before relying on them.
