# AGENTS.md — Writing work orders

Rules for documents under `docs/migration/tasks/`. A work order is a work instruction: a weaker model running as a subagent writes code only from it and looks at nothing else. Assume the implementer cannot infer intent, cannot choose between options, and will not notice missing steps. If a step can be misread, it will be misread. The root `AGENTS.md`, [`../../AGENTS.md`](../../AGENTS.md) and [`../AGENTS.md`](../AGENTS.md) apply as well; this file only adds work-order rules.

## Readers of a work order

* A weaker model executing one task at a time, with no memory of your session and no access to your reasoning.
* Several subagents working at the same time, each owning a different task, and they must not conflict.
* A reviewer who must be able to judge, step by step, what was intended and whether it was done.

Write for all three. Anything left to "judgment" is a documentation defect.

## Working order

1. Read the module specification in `../../architecture/modules/<name>.md`, the `master` reference files it lists, and every contract the module consumes.
2. Write the work order: exact files, interfaces, steps, tests and acceptance commands. The implementer writes complete code from it.
3. Keep code sketches short and comment-free when a signature or data shape is better shown than described. A work order does not require complete files or functions.
4. State the commands the implementer must run and the expected results. Running them and recording actual results belongs to the implementation phase.

## Required structure of a work order file

`tasks/<module>.md` contains, in this order:

1. **Overview**: what the module is for, in three sentences, and a link to `../../architecture/modules/<name>.md`.
2. **Implementer rules**: no comments in code, no new dependencies, modify only the listed files, no `unwrap`/`panic!`/`unsafe` outside tests, verify with the listed commands. Repeat these in every work order; the implementer may read only one file.
3. **Dependency graph and parallelism**: see below.
4. **Final file tree**: one line per file, stating what it is responsible for.
5. **Data flow or architecture sketch**: so the implementer sees how the pieces connect before writing any of them.
6. **Tasks**: numbered, each with the fields below.
7. **Final acceptance**: exact commands, expected output, and the dependency graph check (`cargo metadata`).
8. **Open questions** (optional): only undecided design questions; omit when there are none. Work orders do not record defects; known gaps go into `issues/` uniformly, and an issue's "Related" links back to this work order and the module specification.

## Required fields for each task

Each task is self-contained and states these fields; only the **code sketch** is optional:

* **Purpose**: why this step exists, and what breaks without it. One or two sentences; do not restate the title.
* **Prerequisites**: the task numbers that must be complete, and the exact items this task uses from them.
* **Files**: every file created or modified, with its exact path from the repository root and one line stating its purpose. Mark "create" or "modify". For a modified file, state where the change goes (after which line, inside which function), or give the complete new content.
* **Interfaces**: every public and crate-internal signature this task introduces (types, fields, functions, traits, error variants, events), with parameter meanings, return values, error cases and callers. Other tasks and other modules are written against these, so they must be exact.
* **Steps**: an ordered list. Each step names the file, states what to write and states why. One action per step.
* **Code sketch (optional)**: when a signature or data shape is better shown than described, give a short, comment-free fragment. The complete implementation is written and verified in the implementation phase; complete files or functions are not required. Any fragment follows the repository rules, including the absence of any comments.
* **Cautions and traps**: where a weaker model may go wrong here (API quirks, ordering requirements, panics, blocking calls, lock order, encoding, platform differences), and what to do instead.
* **Tests**: which tests to add or run, in which file, what each asserts, and which fixture it uses. Name a test after the scenario it protects.
* **Completion conditions**: commands with expected results (for example "`cargo test -p logging database` reports 15 passed"). A task without a runnable check is not finished.

## Interfaces and contracts

* Interfaces come from the contracts in the module document. When something is missing, write it into the module document first and update every consumer; do not invent interfaces in a task.
* Show every cross-module interaction as a port: a trait defined in the consumer crate, the fake used in its tests, and the adapter provided by `app`. State which task writes each of the three.
* Use typed errors with stable variants. State which variant each failure maps to.
* Public data types follow the rules in the root `AGENTS.md` (`#[non_exhaustive]`, `Default`, private fields with a builder across crate boundaries).

## Logging and i18n are part of the design

Every work order must state the logging and i18n requirements for each task; "add logging later" is not allowed.

* **Logging**: apart from `types` and `library/`, every crate uses `logging`. For every task that performs IO, long work, a state change or error handling, list the events to emit: level, message, structured fields, and the span (task, session or run ID). Apply the level rules in `../AGENTS.md`, and never put secrets or user content at `info` or above. State where errors are logged (once, where they are handled). `library/` packages use `tracing` directly.
* **i18n**: business crates do not produce UI strings. For every error and event a task introduces, state which stable variant or code the `ui` crate maps to a localized message, and add the key to the `ui` work order (key, default `en` text and `zh-CN` text) instead of putting text in the business crate. Anything shown to the user, including validation messages, notification titles and menu labels, needs a key. Accessibility labels may stay in English. Reuse keys the old application already has from `resources/i18n/`; list the old key next to a new key.
* If a module has neither logging nor user-visible text to localize in a given task, write "no logging" or "no i18n" and explain why, so the omission is visibly intentional.

## Migrated code must cite its source

When a task ports behavior or a data format from the TypeScript version:

* Give the exact path on `master` for every ported function, type or file, for example `master:apps/server/src/agent/bridge/canvas.ts`, and the names of the functions or symbols to read. Tell the implementer to read it with `git show master:<path>` before writing.
* State what to keep (behavior, field names, defaults, edge cases, error text that is part of the data format) and what to discard (HTTP shell, multi-tenancy, JS-only workarounds).
* Cite fixtures: which real files to copy from `master` into `tests/fixtures/`, what to remove (secrets, personal data), and which round-trip test proves compatibility. Unknown fields must be preserved on round trip.
* Never paste TypeScript into a Rust crate. Describe behavior in prose and tests.
* If the `master` code is unclear, or contradicts the module document's description of old behavior, write the difference into open questions; `master` wins for old behavior; for an intentional change to old behavior, state the change and the reason.

## Parallelism

Work is split across several subagents, so the document must state what can run at the same time.

* Provide the dependency graph (a list is enough: `Task 4 needs 1, 3`) and a **parallel group** table: which tasks can run at the same time, in which wave, and what each wave needs to be complete.
* Two tasks may run in parallel only when they modify **different files** and neither needs an interface the other is still writing. Interfaces shared between tasks are written first in their own early task (usually a contract file), so later tasks can proceed in parallel against them.
* Shared files (the crate root with its `mod` lines, `Cargo.toml`, the module index) are edited by exactly one task. If several tasks need to add a line there, the early scaffolding task adds everything in advance and creates the files they reference as empty files or compilable stubs.
* Across modules, state which tasks can start against fakes of another module's ports and which must wait for the real implementation. Each module proceeds against the contracts in its module document; never make one module's task require another module's unfinished code.
* State how results merge: which subagent owns which paths, who runs final acceptance, and that nobody modifies paths outside their task's file list.

## Task size

* A task is one cohesive file or a group of closely related files. The code line count per task is unlimited; split by responsibility and parallelism, not by size.
* At the end of every task the crate must be in a state where `cargo build -p <name>` works. If intermediate warnings cannot be avoided, state exactly which ones and that they must not be suppressed.
* Order tasks so the earliest carry the least risk and other tasks depend on them.

## Testing and verification

* Follow the testing rules in the root `AGENTS.md`: prefer integration tests over unit tests where practical, follow nearby tests for `insta` snapshot usage, keep fixtures under `tests/fixtures/`, use temporary directories, never use real user data, and never call real provider APIs.
* Cover failure, cancellation and progress paths, not only the success path.
* End every work order with the module's completion-condition checklist from `../AGENTS.md`, each item mapped to the command or test that proves it.

## Writing style

* Write instructions in the imperative with concrete nouns: "Create `crates/logging/src/redact.rs` implementing the exported functions and behavior below", not "add redaction support".
* Explain why in prose before any code; never explain in code comments.
* Prefer tables for file lists and interface summaries, code blocks for signatures or examples, and numbered lists for steps.
* Define a term at first use and use the same name for the same thing everywhere.
* No conversation or iteration history, no "as stated earlier", no TODOs. Unknown items go into open questions.
* Numbers such as expected test counts and versions are targets at writing time; the implementer confirms them and updates the document when the implementation differs.

## Review checklist before submitting a work order

* Can a model that has only this file and the repository complete every task without asking questions?
* Does every task state purpose, files, interfaces, steps, cautions, tests and completion conditions?
* Are the code blocks shown comment-free and consistent with the declared interfaces?
* Does every task that needs logging and i18n keys state them?
* Does every migrated behavior give a `master` reference and name its fixtures?
* Are the parallel groups and file ownership explicit, with no two tasks editing the same file?
* Do the final acceptance commands agree with the completion conditions?
