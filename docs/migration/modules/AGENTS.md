# AGENTS.md — Writing module designs

Rules for the documents in `docs/migration/modules/`. One file per module, named after the crate (`logging.md`, `canvas.md`, `node-graph.md`). A module doc is the **design and interface specification** of that module. It is the document other modules, `app` and `ui` code against.

What goes where:

| Document | Holds | Does not hold |
|---|---|---|
| `modules/<name>.md` (this directory) | Responsibility, boundaries, interface design (contract), data formats, error model, behavior rules, acceptance, open questions, references to `master` | Step-by-step implementation, full source files, per-file instructions |
| [`../tasks/<name>.md`](../tasks/) | How to build it: files, steps, verified code, per-task checks, parallel waves | Design rationale beyond a link back to the module doc |
| [`../MIGRATION_PLAN.md`](../MIGRATION_PLAN.md) | Decisions across modules: goals, dependency choices, phases | Per-module interface details |
| [`../AGENTS.md`](../AGENTS.md) | Migration-wide rules | Anything module-specific |

Do not duplicate content between these documents; link instead. The root `AGENTS.md` and [`../AGENTS.md`](../AGENTS.md) apply here as well.

## Lifecycle and status

The header line states the status, priority, owner, type and location, for example `> 状态：契约草案　优先级：P0　负责 agent：未分配　类型：业务 crate　位置：crates/logging/`.

Status moves `placeholder → contracts draft → contracts frozen → in progress → delivered`.

* Only the module's owner changes the status, and only to a state that is true. **Freezing a contract is a decision of the project owner**; do not mark a contract frozen on your own.
* Nobody builds against a contract until it is frozen. A task breakdown (`../tasks/<name>.md`) is written only against a frozen or explicitly "draft verified" contract, and its header says which.
* When code and this document disagree, fix the document in the same change as the code. The document is not allowed to describe a design that was abandoned.

## Required sections, in this order

Every module doc has these sections (Chinese headings, as in the existing files). Write "无" with a reason instead of omitting one.

1. **职责**: what the module is for, in a short list. Say what it owns end to end.
2. **master 现状 / master 参考**: see the dedicated rules below.
3. **边界（不做什么）**: what is explicitly not done here and who does it instead (another module, `app`, `ui`). This section prevents scope creep and duplicate work.
4. **允许的依赖**: internal dependencies (must match the rules in `../AGENTS.md`; every crate except `types` and `library/` depends on `logging`), then third-party crates with purpose, choice and a dated note. Choices follow `MIGRATION_PLAN.md` §3; a different crate needs the check described there.
5. **设计**: whatever the module needs to be understood: storage layout, state machines, data flow, concurrency model, failure and degrade behavior, performance budget. Use diagrams and tables. Explain **why**, so the next person does not undo it.
6. **契约（Contracts）**: see below.
7. **对其他模块的要求**: conventions every consumer must follow (field names, ID formats, usage rules).
8. **验收与测试**: see below.
9. **待定问题**: decisions not made yet, each with the options and a recommendation.

## The contract section

The contract is the public API as seen from outside. It is written before the implementation and kept equal to `src/contracts.rs`.

* **对外提供**: public types, traits, functions and constants as Rust signatures. Show fields, builders, defaults and which types are `#[non_exhaustive]`. Plain data and traits only; no GPUI types and no `anyhow::Error` across the boundary.
* **需要的端口**: traits this module defines for others to implement (the consumer owns the port; `app` provides the adapter). For each port say who implements it and what a fake in tests looks like. Write "无" when there is none.
* **事件与错误**: typed errors with stable variants and when each is returned; events with their payloads; for long-running work the progress, cancellation and result shapes (shared through `types`). No UI text anywhere: say which variant or code `ui` maps to a localized message.
* **数据格式**: every persisted or exchanged format (files, database tables, wire formats): fields, versions, defaults, unknown-field handling, migration direction. For formats inherited from `master`, state compatibility rules and link to the fixtures that prove them.
* **并发与线程**: which calls block, which are async, which thread they may be called from, what is `Send`/`Sync`, how cancellation is signaled. Nothing in a module may block the UI thread.
* **稳定性**: which parts are expected to change, and how (additive only).

Rules for writing interfaces:

* Show the shape, not the implementation: signatures and a sentence per item. Private types and helper functions belong in the tasks, not here.
* Every item says what it is for and its failure behavior. If a consumer could call it wrongly, say what happens.
* Names follow the root `AGENTS.md`: full words, no `Kind` suffix, no `Ctx`.
* Prefer one narrow, additive API over a wide one. When unsure, leave it out and list it under open questions.

## References to `master`

The `master` branch is the previous TypeScript/Vue version and the source of truth for **behavior and data formats**. Each module doc must say what exists there, so implementers read the right code before writing.

* Use the heading **master 参考** when the module migrates existing behavior, and **master 现状（新版不迁移，是重新设计）** when it replaces something that is only loosely related.
* List exact paths on `master` (`apps/server/src/...`, `packages/...`) and the symbols to read: functions, types, routes, store names. A directory name alone is not enough once the module is in progress; the list built from directory names at placeholder time must be replaced by a list built from reading the files.
* For each path, one line each on: what it does, **what to keep** (behavior, field names, defaults, error cases, edge cases, ordering guarantees), and **what to drop** (HTTP shell, multi-tenant, JS-only workarounds, Electrobun-specific code).
* Point at the data: where the old format is written and read, a real sample to copy as a fixture, and the compatibility rule (unknown fields kept, IDs unchanged, relative paths unchanged).
* Record behaviors that are easy to miss: implicit defaults, normalization on load, ordering, timing, retries, limits, platform branches (for example code that only runs on one OS).
* Say when `master` has nothing relevant, so the reader knows the search was done.
* If `master` contradicts this document, `master` wins on behavior; fix the document or record the discrepancy under open questions.
* Read files with `git show master:<path>`. Never paste TypeScript into the doc or the crate; describe behavior in words and in tests.
* Paths under "Not migrated" in `../AGENTS.md` are never listed as references.

## Cross-cutting requirements to design in

State how the module handles each of these, or "不适用" with the reason:

* **Logging**: which events the module emits (level, target, fields), which spans it opens (task, session, run), and what it must never log. Rules are in `../AGENTS.md`; `library/` packages use `tracing` directly.
* **i18n**: the module produces no UI strings. List the errors and states `ui` has to localize, so the `ui` doc can derive its keys.
* **Data safety**: which user data it reads or writes, and that all writes go through `workspace`. Deletions need explicit, operation-specific confirmation.
* **Cancellation and progress**: for every long operation, how it is cancelled and how progress is reported.
* **Failure and degradation**: what happens when disk, network, a provider or a subprocess fails; what is retried, what is surfaced.
* **Performance**: the budget that matters for the module (latency, memory, throughput) tied to the targets in `MIGRATION_PLAN.md`, and how it is measured.
* **Platform**: macOS is the first target; list Windows and Linux differences that affect the design.
* **Security and privacy**: secrets handling, sandboxing, paths and symlinks, untrusted input.

## Acceptance and tests

* List behaviors, not test names: each item is something a reviewer can check, grouped as in the existing docs.
* Include old-data round trips where the module reads or writes user data (fixtures copied from `master`, secrets and personal data removed), behavior comparisons with `master`, and cancellation, failure and progress paths.
* Mark each item as covered by the reference implementation or as a known gap. Do not list an acceptance item the tests do not cover without saying so.
* Say which tests need a platform or hardware the CI does not have.
* Follow the testing rules in the root `AGENTS.md`; say which tests are integration tests and which need `insta` snapshots.

## Open questions

* One bullet per question, with the options, your recommendation and what depends on the answer.
* Questions only the project owner can answer (naming, directories, licenses, product behavior, freezing a contract) are marked as such and are not decided by the implementer.
* Remove a question once it is decided and move the decision into the relevant section or `MIGRATION_PLAN.md`.

## Writing style

* Chinese prose, English identifiers and code, matching the existing module docs.
* Code blocks in module docs are interface sketches and are kept free of comments, like all code in this repository. Explain in the surrounding prose or in a table.
* Prefer tables for dependencies, errors, fields and file lists; short diagrams for flows; short paragraphs for rationale.
* Define a term where it first appears and keep the same name for the same thing across all module docs.
* Dated facts (stars, versions, benchmark numbers) carry their date.
* No conversation or iteration history, no "as discussed", no TODOs.

## Changing a module doc

* A change to a frozen contract is its own change: update this module's doc and every consumer doc affected, say what breaks, and prefer additive changes.
* A consumer that needs something missing writes the port it wants in its own doc and asks `app` to adapt; it does not edit another module's doc.
* Changing a dependency edge between workspace crates updates the affected module docs and `MIGRATION_PLAN.md` §2 first.
* When a module's design changes, update `../tasks/<name>.md` in the same change or mark it out of date at its top.

## Review checklist

* Can another module's author code against the contract section alone?
* Does every public item state its purpose and failure behavior, with no UI strings?
* Are `master` paths and symbols listed after actually reading them, with what to keep and drop?
* Do boundaries say who does the neighboring work?
* Are logging, i18n, data safety, cancellation, failure, performance and platform each addressed?
* Does acceptance separate covered items from gaps, and include old-data round trips where relevant?
* Are open questions decided where possible and owner-only questions marked?
* Does the document match the code and the task breakdown?
