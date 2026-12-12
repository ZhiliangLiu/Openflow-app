# AGENTS.md — Writing module designs

Rules for documents under `docs/architecture/modules/`. One file per module, named after the crate (`logging.md`, `canvas.md`, `node-graph.md`). A module document is the module's **design and interface specification**. Other modules, `app` and `ui` code are written against it.

Content ownership:

| Document | Contains | Does not contain |
|---|---|---|
| `modules/<name>.md` | Responsibilities, boundaries, interface design (contracts), data formats, error model, behavior rules, acceptance, open questions, references to `master` | Step-by-step implementation, complete source files, per-file instructions |
| [`../migration/tasks/<name>.md`](../migration/tasks/) | How to build: files, steps, verified code, per-task checks, parallel waves | Design rationale beyond links back to the module document |
| [`../migration/MIGRATION_PLAN.md`](../migration/MIGRATION_PLAN.md) | Cross-module decisions: goals, dependency choices, phases | Interface details of individual modules |
| [`../migration/AGENTS.md`](../migration/AGENTS.md) | Global migration rules | Anything module-specific |

Do not repeat content across these documents; link instead. The root `AGENTS.md`, [`../migration/AGENTS.md`](../AGENTS.md) and [`../migration/AGENTS.md`](../migration/AGENTS.md) apply as well.

## Compatibility and coverage

The application opens semantic projects and version 2 canvases. Legacy projects and canvases are refused in place. The built-in AI migration guide reads the authorized legacy source and writes migratable content to a separate new project. Independent formats, including global settings, follow their owning modules' compatibility rules. Use `master` to verify retained behavior and use sanitized legacy samples for refusal and migration replay. See `MIGRATION_PLAN.md` §4 for acceptance.

Each module's design covers, in one pass, all of the `master` code and desktop features related to it. Online operations such as account subscriptions and product announcements are excluded. Do not leave old features for a later phase. `master` is a coverage checklist, not an implementation template: redesign, merge, optimize and extend the old code instead of copying it line by line. Old behavior the document misses is an omission; intentionally changed behavior states the change and the reason; behavior deliberately not migrated states the reason and the replacement.

## Header and currency

The header line states priority, owner, type and location, for example `> Priority: P0　Owning agent: unassigned　Type: business crate　Location: crates/logging/`.

When code and this document disagree, fix the document in the same change. A document must not describe a design that has been abandoned.

## Required sections (in order)

Every module document has the following sections (English headings, matching the existing files). Use "None" with a reason in place of an omitted section.

1. **Responsibilities**: what the module is for, in a short list. State what it owns end to end.
2. **master state / master reference**: see the dedicated rules below.
3. **Boundaries (what it does not do)**: what is explicitly not done here, and who does it instead (another module, `app`, `ui`). This section prevents scope creep and duplicate work.
4. **Allowed dependencies**: internal dependencies (must follow the rules in `../migration/AGENTS.md`; apart from `types` and `library/`, every crate depends on `logging`), then third-party crates with their purpose, choice and a dated note. Choices follow `MIGRATION_PLAN.md` §3; using a different crate requires the checks described there.
5. **Design**: everything needed to understand the module: storage layout, state machines, data flow, concurrency model, failure and degradation behavior, performance budgets. Use diagrams and tables. Explain **why**, so the next person does not overturn it.
6. **Contracts**: see below.
7. **Requirements on other modules**: the conventions every consumer must follow (field names, ID formats, usage rules).
8. **Acceptance and testing**: see below.
9. **Open questions**: undecided items, each with options and a recommendation.

## Contract section

The contract is the public API as seen from outside. It is written before implementation and kept consistent with `src/contracts.rs`.

* **Provided**: public types, traits, functions and constants, expressed as Rust signatures. Show fields, builders, defaults, and which types are `#[non_exhaustive]`. Only plain data and traits are allowed; no GPUI types at the boundary, and no `anyhow::Error`.
* **Required ports**: traits this module defines and others implement (the consumer owns the port; `app` provides the adapter). For each port, state who implements it and what the fake in tests looks like. Write "None" when there are none.
* **Events and errors**: typed errors with stable variants, and when each is returned; events and their payloads; the progress, cancellation and result shapes of long-running work (shared through `types`). No UI text anywhere: state which variant or code `ui` maps to a localized message.
* **Data formats**: every persisted or exchanged format (files, database tables, wire formats): fields, versions, defaults, unknown-field handling, migration direction. For every supported format inherited from `master`, state its compatibility rules and link its fixtures. Describe legacy project data only where it is used for refusal, comparison or migration.
* **Concurrency and threading**: which calls block, which are async, from which thread they may be called, which types are `Send`/`Sync`, how cancellation is signalled. Nothing in the module may block the UI thread.
* **Stability**: which parts are expected to change, and how (additive only).

Rules for writing the interface:

* Show shape, not implementation: signatures plus one sentence per item. Private types and helper functions belong in the work order, not here.
* State the purpose and failure behavior of every item. If a consumer can call it wrongly, say what happens.
* Naming follows the root `AGENTS.md`: full words, no `Kind` suffix, no `Ctx`.
* Prefer one narrow, additive API over a broad one. When unsure, omit it and list it under open questions.

## Reference to `master`

The `master` branch is the previous TypeScript/Vue version and the source of truth for **old behavior and data formats**. Every module document must state what is there, so the implementer reads the right code before starting.

* Use the heading **master reference** when the module migrates existing behavior; use **master state (not migrated, redesigned)** when the module only replaces loosely related content.
* List the exact paths on `master` (`apps/server/src/...`, `packages/...`) and the symbols to read: functions, types, routes, store names. Directory names alone are not enough; build the list by reading the files.
* For each path, add one line stating what it does, **what to keep** (behavior, field names, defaults, error cases, edge cases, ordering guarantees) and **what to discard** (HTTP shell, multi-tenancy, JS-only workarounds, Electrobun-specific code).
* Point to the data: where the old format is written and read, and a real sample that can be copied as a fixture. State which historical formats are migration inputs and which independent formats still round-trip. Link sanitized refusal or replay fixtures for legacy project data.
* Record behavior that is easy to miss: implicit defaults, normalization on load, ordering, timing, retries, limits, platform branches (for example code that runs only on one operating system).
* Also state when `master` has nothing relevant, so the reader knows the search was done.
* If the module document's description of old behavior contradicts `master`, `master` wins: fix the document or record the difference under open questions; for an intentional change to old behavior, state the change and the reason, and do not treat it as a contradiction.
* Read files with `git show master:<path>`. Never paste TypeScript into documents or crates; describe behavior in prose and tests.
* The paths under "Not migrated" in `../migration/AGENTS.md` are never ported. Route and view files there are read only for behavior the module document names.

## Cross-cutting requirements the design must cover

State how the module handles each of the following, or write "Not applicable" and why:

* **Logging**: which events the module emits (levels, target, fields), which spans it opens (task, session or run), and what it never logs. Rules are in `../migration/AGENTS.md`; `library/` packages use `tracing` directly.
* **i18n**: modules do not produce UI strings. List the errors and states `ui` must localize, so the `ui` document can derive its keys.
* **Data safety**: which user data the module reads and writes, and that all writes go through `workspace`. Deletion requires explicit, operation-specific confirmation.
* **Cancellation and progress**: for each long operation, how it is cancelled and how progress is reported.
* **Failure and degradation**: what happens when disk, network, provider or a child process fails; what is retried and what is shown to the user.
* **Performance**: the module's important budgets (latency, memory, throughput), tied to the targets in `MIGRATION_PLAN.md`, and how they are measured.
* **Platforms**: macOS is the first target; list the Windows and Linux differences that affect the design.
* **Security and privacy**: secret handling, sandboxing, paths and symlinks, untrusted input.

## Acceptance and testing

* List behaviors, not test names: each item is something a reviewer can check, grouped the way the existing documents group them.
* Where the module reads or writes user data, test round trips of supported formats, compare retained behavior against `master`, and cover cancellation, failure and progress. Test read-only legacy refusal and recorded AI migration at the project boundary with sanitized legacy project fixtures.
* Write items already covered by the reference implementation into acceptance; record uncovered items per `../../issues/AGENTS.md`. Module documents do not record defects and do not contain gap sections or summaries; an issue's "Related" links back to this module document and work order.
* State which tests need a platform or hardware CI does not have.
* Follow the testing rules in the root `AGENTS.md`; state which tests are integration tests and which need `insta` snapshots.

## Open questions

* One item per question, with options, a recommendation, and what depends on the answer.
* Mark questions only the project owner can answer (naming, directories, licenses, product behavior, frozen contracts) as owner questions; implementers do not decide them on the owner's behalf.
* Once a question is decided, remove it and move the decision into the relevant section or `MIGRATION_PLAN.md`.

## Writing style

* English prose, English identifiers and code, consistent with the existing module documents.
* Code blocks in module documents are interface sketches, comment-free like all code in the repository. Explain them in the surrounding text or a table.
* Prefer tables for dependencies, errors, fields and file lists; short diagrams for flows; short paragraphs for rationale.
* Define a term at first use and use the same name for the same thing across all module documents.
* Date facts that carry dates (stars, versions, benchmark numbers).
* No conversation or iteration history, no "as stated earlier", no TODOs.

## Editing module documents

* A contract change is a separate change: update this module document and every affected consumer document, state what breaks, and prefer incremental changes.
* A consumer that needs missing content writes the port it wants in its own document and asks `app` to adapt it; it does not edit another module's document.
* To change a dependency edge between workspace crates, first update the affected module documents and `MIGRATION_PLAN.md` §2.
* When a module design changes, update `../migration/tasks/<name>.md` in the same change. A work order that no longer matches the design is rewritten, not marked outdated.

## Review checklist

* Can the author of another module write code from the contract section alone?
* Does every public item state its purpose and failure behavior, with no UI strings?
* Are the `master` paths and symbols listed after actually reading them, with what to keep and discard stated?
* Does the boundaries section state who does the adjacent work?
* Are logging, i18n, data safety, cancellation, failure, performance and platforms all addressed?
* Does acceptance cover supported-format round trips and, at the project boundary, zero-write legacy refusal and the recorded AI migration?
* Are open questions decided where possible, and are questions only the owner can answer marked?
* Does the document cover all `master` features in its scope in one pass, replacing copying with redesign and extension, and is the compatibility promise limited to supported formats and the documented refusal and migration paths?
* Is the document consistent with the code and the work order?
