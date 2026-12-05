# AGENTS.md — Writing task breakdowns

Rules for writing the documents in `docs/migration/tasks/`. A task breakdown is a work order: a weak model, running as a subagent, will write the code from it and nothing else. Assume the implementer cannot infer intent, cannot choose between options, and will not notice a missing step. If a step can be misread, it will be. The root `AGENTS.md`, [`../../AGENTS.md`](../../AGENTS.md) and [`../AGENTS.md`](../AGENTS.md) apply as well; this file only adds rules for breakdowns.

## Who reads a breakdown

* A weak model, one task at a time, with no memory of your session and no access to your reasoning.
* Several subagents at once, each owning a different task, who must not collide.
* A reviewer who must be able to tell, per step, what was intended and whether it was done.

Write for all three. Anything left to "judgment" is a defect in the document.

## Order of work

1. Read the module spec in `../modules/<name>.md`, the `master` reference files it lists, and every contract the module consumes.
2. Write the breakdown: exact files, interfaces, steps, tests and acceptance commands. The implementer writes the full code from it.
3. Keep code sketches short and comment-free when a signature or data shape is easier to show than describe. Complete files and functions are not required in the breakdown.
4. State the commands the implementer must run and the expected results. Running them and recording the actual results belongs to the implementation phase.

## Required structure of a breakdown file

`tasks/<module>.md` contains, in this order:

1. **Overview**: what the module is for, in three sentences, and a link to `../modules/<name>.md`.
2. **Rules for the implementer**: no comments in code, no new dependencies, only touch the listed files, no `unwrap`/`panic!`/`unsafe` outside tests, verify with the listed commands. Repeat these in every breakdown; the implementer may only read one file.
3. **Dependency graph and parallelism**: see below.
4. **Final file tree**, with one line per file saying what it is responsible for.
5. **Data flow or architecture sketch** so the implementer sees how the pieces connect before writing any of them.
6. **Tasks**, numbered, each with the fields below.
7. **Final acceptance**: exact commands, expected output, and the dependency-graph check (`cargo metadata`).
8. **Open questions and known gaps**, honestly listed.

## Required fields of every task

Each task is self-contained and states these fields; only **Code sketch** is optional:

* **Purpose**: why this step exists and what breaks without it. One or two sentences, not a restatement of the title.
* **Prerequisites**: task numbers that must be finished, and the exact items from them this task uses.
* **Files**: every file created or modified, as an exact path from the repository root, with one line saying what the file is for. State "create" or "modify". For a modified file, say where the change goes (after which line, inside which function) or give the whole new content.
* **Interfaces**: the full public and crate-internal signatures this task introduces (types, fields, functions, traits, error variants, events), with parameter meaning, return value, error cases and who calls it. Other tasks and other modules are written against these, so they must be exact.
* **Steps**: an ordered list. Each step names the file, says what to write, and says why. One action per step.
* **Code sketch (optional)**: a short, comment-free snippet when a signature or data shape is easier to show than describe. The full implementation is written and verified in the implementation phase; complete files or functions are not required. Any snippet follows the repository rules, including no comments of any kind.
* **Notes and traps**: what a weak model would likely get wrong here (API quirks, ordering requirements, panics, blocking calls, locking order, encoding, platform differences), and what to do instead.
* **Tests**: which tests to add or run, in which file, what each asserts, and the fixture it uses. Name tests after the scenario they protect.
* **Done when**: commands with expected results (for example "`cargo test -p logging database` reports 15 passed"). A task without a runnable check is not finished being written.

## Interfaces and contracts

* Interfaces come from the contract in the module doc. If something is missing, write it into the module doc first and update every consumer; do not invent an interface inside a task.
* Show every cross-module interaction as a port: the trait defined in the consumer's crate, the fake used in its tests, and the adapter that `app` provides. Say which task writes which of the three.
* Use typed errors with stable variants. State which variant each failure maps to.
* Public data types follow the root `AGENTS.md` rules (`#[non_exhaustive]`, `Default`, private fields with builders across crate boundaries).

## Logging and i18n are part of the design

Every breakdown must say, task by task, how each requires them; "add logging later" is not allowed.

* **Logging**: every crate except `types` and `library/` uses `logging`. For each task that performs IO, long-running work, a state change or error handling, list the events to emit: level, message, structured fields, and the span (task, session or run ID). Apply the level rules in `../AGENTS.md` and never put secrets or user content at `info` or above. State where an error is logged (once, where it is handled). `library/` packages use `tracing` directly.
* **i18n**: business crates produce no UI strings. For each error and event a task introduces, say which stable variant or code the `ui` crate maps to a localized message, and add the key to the `ui` breakdown (keys, default `en` text, and `zh-CN` text) rather than putting text in the business crate. Anything shown to a user, including validation messages, notification titles and menu labels, gets a key. Accessibility labels may stay in English. Keys are reused from `resources/i18n/` where the old app already had them; list the old key next to the new one.
* If a module has neither logging nor user-visible text to localize in a given task, write "no logging" or "no i18n" with the reason, so the omission is clearly deliberate.

## Migrated code must point at its origin

When a task ports behavior or data formats from the TypeScript version:

* Give the exact path on `master` for each ported function, type or file, for example `master:apps/server/src/agent/bridge/canvas.ts`, plus the function or symbol names to read. Tell the implementer to read it with `git show master:<path>` before writing.
* Say what to preserve (behavior, field names, defaults, edge cases, error text that is part of a data format) and what to drop (HTTP shell, multi-tenant, JS-only workarounds).
* Reference fixtures: which real files to copy from `master` into `tests/fixtures/`, what to strip (secrets, personal data), and which round-trip test proves compatibility. Unknown fields must survive the round trip.
* Never paste TypeScript into the Rust crate. Describe the behavior in words and tests.
* If the `master` code is unclear or contradicts the module doc, write the discrepancy under open questions; `master` wins on behavior.

## Parallelism

The work will be split across subagents, so the document must say what can run at the same time.

* Provide a dependency graph (a list is enough: `task 4 needs 1, 3`) and a **parallel groups** table: which tasks can run simultaneously, in which wave, and what each wave needs to have finished.
* Two tasks may run in parallel only if they touch **different files** and neither needs an interface that the other is still writing. Interfaces shared between tasks are written first, in their own early task (typically the contracts file), so later tasks can proceed in parallel against them.
* Shared files (a crate root with `mod` lines, `Cargo.toml`, a module index) are edited by exactly one task. If several tasks need a line there, the early scaffolding task adds all of them up front, with the files they refer to created empty or as stubs that compile.
* Across modules, say which tasks can start against fakes of another module's ports and which must wait for the real thing. Each module proceeds against the contract in its module doc; never order work so that one module's tasks need another module's unfinished code.
* Say how results are merged: which subagent owns which paths, who runs the final acceptance, and that nobody edits paths outside their task's file list.

## Task size

* One task is one cohesive file or one tightly related set of files. There is no limit on lines of code per task; split by responsibility and by what can run in parallel, not by size.
* Every task leaves the crate in a state where `cargo build -p <name>` works. If intermediate warnings are unavoidable, say exactly which ones and that they must not be suppressed.
* Order tasks so the earliest ones are the lowest risk and the ones others depend on.

## Tests and verification

* Follow the testing rules in the root `AGENTS.md`: integration tests over unit tests where practical, `insta` snapshots following nearby tests, fixtures under `tests/fixtures/`, temporary directories, no real user data, no live provider APIs.
* Cover failure, cancellation and progress paths, not only success.
* Each breakdown ends with the module's definition-of-done list from `../AGENTS.md`, each item mapped to the command or test that proves it.

## Style

* Write instructions as imperatives with concrete nouns: "create `crates/logging/src/redact.rs` with the exported functions and behavior below", not "add redaction support".
* Explain the why in prose before any code; never in code comments.
* Prefer tables for file lists and interface summaries, code blocks for signatures or examples, numbered lists for steps.
* Define a term where it first appears, and use the same name for the same thing everywhere.
* No conversation or iteration history, no "as discussed", no TODOs. Unknowns go under open questions.
* Numbers such as expected test counts and versions are targets at the time of writing; the implementer confirms them and updates the document when the implementation differs.

## Review checklist before committing a breakdown

* Could a model that has only this file and the repository complete every task without asking a question?
* Does every task state its purpose, files, interfaces, steps, notes, tests and done-when check?
* Are any shown code blocks comment-free and consistent with the stated interfaces?
* Are logging events and i18n keys specified for every task that needs them?
* Are `master` references given for every migrated behavior, with fixtures named?
* Are parallel groups and file ownership unambiguous, with no two tasks editing the same file?
* Do the final acceptance commands match the definition of done?
