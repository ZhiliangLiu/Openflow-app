---
name: design-handoff
description: 'Bridge a module design session and a separate implementation session: the design session turns the approved module design and task breakdown into a self-contained handoff prompt; the implementation session reads it, reviews the design, asks every question and suggestion in one batch, waits for answers, then implements all tasks in one pass. Use whenever work is split across sessions — preparing or receiving a handoff prompt, handing a task list to another agent, or starting implementation from someone else’s design — including when the user says "写一段 prompt 给下一个 session" (write a prompt for the next session), "把这个设计交给实现 session" (hand this design to the implementation session), or "按这份施工单实现" (implement from this work order).'
---

# Design Handoff

Two sessions, one protocol. The design session owns the documents; the implementation session owns the code. The handoff prompt is the only thing that crosses between them, so it must carry the goal, the background, the exact documents to read, and the two-phase protocol. It must not depend on the design session's memory.

The prompt is pasted text, not a repository document. Keep it to roughly one page and point at the documents that hold the detail. Duplicating the design into the prompt creates a copy that drifts.

## Mode A: Write the handoff (design session)

### 1. Make the design handoff-ready

The implementation session must be able to finish without making design decisions. Check the module's documents before writing the prompt:

- The module spec `docs/architecture/modules/<name>.md` follows `docs/architecture/AGENTS.md`: responsibilities, boundaries, contracts, errors, data formats, concurrency, acceptance, and open questions.
- The task breakdown `docs/migration/tasks/<name>.md` exists and follows `docs/migration/tasks/AGENTS.md`: every task has purpose, prerequisites, files, interfaces, steps, pitfalls, tests, and a runnable completion condition.
- No two tasks edit the same file at the same time; a scaffolding task may create stubs that later tasks replace, and the breakdown says which task owns each file after the stub.
- The stated baseline is true now: which crates and files exist, which are created by T1, which dependencies have landed, and the branch or commit the work starts from.
- Every public type and function the tasks need already appears in the spec's contract section. The implementer must not invent interfaces.
- Remaining questions are decided, or marked owner-only under Open Questions with options and a recommendation.
- The spec and task breakdown agree on interfaces, commands, counts, and cross-references; duplicated contract text has not drifted apart.
- Acceptance items that cannot be verified in this environment are recorded in `issues/` with an index entry, not silently skipped.
- Cross-cutting requirements are covered or explicitly marked not applicable: logging, i18n, data safety, cancellation, failure, performance, platform, security.
- Ported behavior names the `master` paths and symbols to read, and the fixtures that prove compatibility.
- Acceptance commands are exact, runnable in this workspace, and consistent between the spec's completion conditions and the task breakdown.

If the task breakdown is missing, write it first; a prompt that asks the implementer to plan is not a handoff. If a check fails because of a design decision, resolve it now or record it as an owner question. Do not push it into the prompt as "figure it out" — every decision left open becomes a question batch later. Do not compensate for a document defect inside the prompt either: a decision that lives only in the prompt is not resolved, because the next reader of the documents will not see it. Fix the spec and the task breakdown first, then write the prompt.

### 2. Write the prompt

Fill this template in the language of the design documents (English in this repository). Replace every placeholder; delete nothing.

````markdown
You are the implementation session for the `<module>` module. This prompt is the only handoff material that crosses sessions; the full background and specification are in the documents listed below. Review first, then implement in one pass. Before starting, read Mode B of `.agents/skills/design-handoff/SKILL.md` (if that file exists).

## Protocol (execute in order)

1. Read the documents and code first; do not change any file.
2. Output all questions and suggestions in one batch: for each, give the document location, why it matters, the options and their pros and cons (whether each fixes the root cause or only mitigates the symptom), your recommendation, and whether it blocks. Put blocking questions first. On the last line write "If everything is answered as recommended, I will ...".
3. Stop and wait for the answers. Do not write code, do not edit documents, do not start with tasks that are "unaffected".
4. After receiving the answers, complete all tasks in one pass: read the documents updated by the design session first, fill in any answer not yet reflected in the documents, then implement all tasks in dependency order, run each task's completion condition, and finally run the final acceptance.
5. Ask no further design questions during implementation. If you are truly blocked, stop and report in one batch; do not guess and do not ask one item at a time.

## Goal

<What the module does, what this delivery is, in one sentence.>

## Background

<Why we are doing this, the current code state, dependencies already delivered, what is explicitly out of scope this time. Five to ten lines, no conversation history.>

## Required reading (in order)

1. `docs/architecture/modules/<name>.md` — module specification and contract, in full.
2. `docs/migration/tasks/<name>.md` — work order, in full.
3. `docs/migration/MIGRATION_PLAN.md` §<n> — <why read it>.
4. `docs/migration/AGENTS.md`, `docs/architecture/AGENTS.md`, `docs/migration/tasks/AGENTS.md` — rules.
5. `master` reference, read with `git show master:<path>`: <symbol> in <path>, keep <behavior/fields/boundaries>, discard <shell/platform code>.
6. Related contracts: `docs/architecture/modules/<other>.md` §contract, `crates/<other>/src/contracts.rs` — <what is consumed or provided>.

## Scope

- Modify only: <crate, file list>.
- Do not modify: <other modules, other documents, lock file rules, etc.>.
- Implement in a separate git worktree based on the `<branch>` branch.

## Decided decisions and constraints

- The contract in `<name>.md` §contract is authoritative; do not add or remove interfaces on your own.
- Use only the dependencies locked by T1; add no new dependencies.
- Code rules: <no comments, no unwrap/panic!/unsafe in production code, test fixtures and temporary directories, etc.>.
- Logging and i18n: <specific requirements for this module, or "no logging / no i18n" and why>.

## Delivery and acceptance

- Complete all tasks in `tasks/<name>.md`.
- Each task's completion condition is in that task; final acceptance: <exact commands and expected results>.
- Keep documents and code consistent; correct documents in the same change when implementation reveals a deviation.
- At the end, give an implementation report: completed tasks, commands run and results, document changes, deviations, unfinished items, follow-up suggestions.
````

Prompt rules:

- A fresh session with only this prompt and the repository can act on it. No "as discussed", no references to the design session's reasoning.
- Every document reference is an exact path, with a section anchor when only part is needed. Every `master` reference names the symbols to inspect, not just the directory.
- State what is out of scope as clearly as what is in scope; the implementer will otherwise fill the gap.
- Every constraint must be satisfiable by every task. If a prompt rule conflicts with a task step, fix the rule or the task before handing off; the implementer cannot satisfy both.
- Do not paste the design or code into the prompt. Link the documents. If the prompt grows past about one page, the excess is usually a decision that belongs in the documents or a detail that belongs behind a link.
- Keep the protocol section verbatim. It is the gate, not a suggestion.

### 3. Hand it over

Tell the user to paste the prompt into a fresh implementation session. Keep the design session available until the question batch is answered, because answers may change the module documents.

### 4. Answer the question batch

When the batch comes back, answer every item in one reply. If an answer changes the design, update the module spec and task breakdown first, plus every consumer document the change affects; do not leave the documents contradicting the answer. If an answer is owner-only, say who decides and what is blocked until then. End with a short "Updated <paths>; continue per the answers" so the implementation session can start its single pass without re-reading the whole design.

If the batch reveals that the design was not handoff-ready, fix the documents before replying. The round trip is the cost of discovering the gap; the next handoff should not repeat it.

## Mode B: Consume the handoff (implementation session)

### Phase 1: Read before judging

Read the prompt, then the listed documents in order, then the current state of the code: crate tree, `Cargo.toml`, `src/contracts.rs`, existing tests. Do not edit anything yet. Reading first is what separates a review from a reaction to the first paragraph.

### Phase 2: Review, ask once, stop

Review the design against the repository as it is:

- The prompt is complete: no placeholders left, and every path and section anchor it names exists (or is explicitly marked as created by the work).
- The stated baseline is true: files said to be missing are missing, files said to exist exist, and the branch or commit still holds.
- Every prompt constraint is satisfiable by every task.
- Contract completeness and consistency with existing consumers and ports.
- Task interfaces match the spec's contract section; no task invents an interface.
- Task ordering: can every task build on the previous one, and is each crate buildable at the end of its task?
- File ownership: no two tasks edit the same file concurrently; a scaffolding stub has one owner and the breakdown names the later owner.
- Acceptance commands: do they exist and can they run here? Are items that cannot run recorded in `issues/` instead of skipped?
- Cross-cutting requirements: logging, i18n, data safety, cancellation, failure, performance, platform, security.
- `master` references for ported behavior: present, specific, and consistent with the spec.
- Risks the design should have covered: data loss, concurrency, platform differences, security, logging, i18n.
- Anything the implementer would have to decide that the design should have decided.

Then output one batch, in the handoff's language. If the harness has a structured question tool, submit the batch with it; otherwise use this format:

````markdown
## Handoff review

Read: <documents and code paths>
Conclusion: <ready to start / N blocking issues>

### Blocking issues

1. **<title>** — `docs/migration/...` §<section> / T<n>
   - Current state and impact: ...
   - Options: A (pros/cons); B (pros/cons)
   - Recommendation: A, because ...
   - Blocking: yes (blocks which tasks) / no

### Non-blocking suggestions

1. **<title>** — `docs/migration/...` §<section>
   - Suggestion: ...
   - Rationale: ...

### If everything is answered as recommended

I will implement T1 → T<n>, run <command> per task, and finally run <final acceptance>; after the design session updates the documents, I will only fill in answers not yet reflected there.
````

Then stop. Do not write code, do not edit documents, do not start with the safest task while waiting. A wrong decision repeated across ten tasks costs more than one round trip.

### Phase 3: After the answers, implement in one pass

- Re-read the sections the design session updated. Do not re-apply answers already encoded there; fill only what an answer left out, and update documents where implementation reality diverges.
- Implement every task in dependency order. Follow the task breakdown exactly; do not skip steps or invent interfaces.
- Run each task's completion command before moving on, and the final acceptance at the end. Keep the crate buildable after every task.
- Progress updates are fine; new design questions are not. If something truly blocks you, stop and send one batched blocker report instead of guessing or asking one item at a time.
- Where reality diverges from the documents, update the documents in the same change and list the deviation in the report.
- If the task list itself is wrong (wrong order, missing file, impossible acceptance), that is a design defect: stop and report it rather than silently patching the plan.

### Final report

Report in the conversation, not as a new repository document. The user of this session needs the outcome; the documents need only the corrected facts.

````markdown
## Implementation report

- Completed: <T1–T10, or list item by item>
- Baseline: <worktree, branch and starting commit>
- Verification: `<command>` → <result>; `<test command>` → <N passed>; `<clippy/fmt>` → <result>
- Code review: <code-review-skill findings and how they were handled>
- Document changes: <what changed and why>
- Deviations: <differences from the work order, and how the documents were corrected>
- Unfinished / blocked: <none, or specific items>
- Follow-up suggestions: <actionable items>
````

## Checks

Before handing over: the prompt names every document the implementer needs, the acceptance commands are real, and no open design decision is left for the implementer.

Before starting implementation: the implementer read the documents, the question batch covers all blocking issues, and no file was changed before the answers arrived.

After implementation: every task's completion condition ran, the final acceptance passed, the documents match the code, and the report lists deviations instead of hiding them.

## Repository specifics

- Module specs live in `docs/architecture/modules/<name>.md`; task breakdowns in `docs/migration/tasks/<name>.md`. Their `AGENTS.md` files are normative.
- Do all code changes in a git worktree, never in the primary checkout.
- Code has no comments; production code avoids `unwrap`, `panic!`, `unsafe`, and `println!`; business crates log through `logging` and never produce UI strings.
- After every code change, run the `code-review-skill` skill on the diff and address its findings before reporting back.
