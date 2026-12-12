# AGENTS.md — issues directory

This directory records capabilities in the migration that are not yet implemented, not yet verified, or deliberately deferred; each file holds exactly one gap. This file defines how to write and fix those files; the rules for module specifications, work orders and `docs/migration/` still apply.

## One gap per file

- File names use `<module>-<slug>.md`, where `module` matches `crates/<module>` and `slug` describes the gap itself in kebab-case.
- Multiple symptoms caused by the same root cause go in one file; different root causes are not merged, even when they come from the same module.
- This directory holds unresolved gaps only. Do not write `status`, priority, dates or "fixed" markers; after a fix, move the file unchanged to `archive/issues/` at the repository root instead of changing its status or leaving it here.
- This directory records gaps only; it does not contain module designs, task steps or change history. Design belongs in `docs/architecture/modules/<module>.md`, and execution steps belong in `docs/migration/tasks/<module>.md`.

## File structure

Every file contains, in this order:

1. **Title**: one sentence stating what is missing; do not use vague titles such as "TODO" or "Problem".
2. **Module**: one line, `Module: <crate>`.
3. **Background**: why the gap exists. State the old behavior (with a `master:<path>` or the old repository/file), the decisions already made, where the current implementation stopped, and why it was not completed in the previous batch.
4. **Current gap**: the specific capability missing now, citing exact types, traits, files, commands or data formats. Do not just write "not implemented".
5. **Impact**: which user paths or callers are affected, what they see on failure, and whether there is a risk of data loss, duplicate payment or unrecoverable state.
6. **Suggested next steps**: an ordered, executable plan, including the owning module, the files to add or modify, the old cases to reuse, and a verifiable closing condition at the end (a test, command or manual acceptance).
7. **Related**: must link the corresponding module specification and work order, and link related issues, code or fixtures as needed; do not copy their body text.

Writing requirements:

- Use current facts; do not write session traces such as "discussed earlier" or "decided in this migration".
- Use repository-relative paths; for sources outside the repository, write the name and file, not a local absolute path.
- Do not write secrets, real user content, signed URLs, or output of external commands that can be executed directly.
- Cite code symbols or tests where possible; do not paste large implementation fragments.
- Update the index table in `README.md` with one sentence stating which gap the file records.

## Fix rules

When fixing an issue, fix it completely in one pass; **adding new issue files is forbidden**.

- Do not split the same problem into "fix part now, open another issue for the rest", and do not only mitigate symptoms. The root cause, all callers, data migration, error handling, cancellation paths, tests and documentation must be completed in the same fix.
- Related gaps uncovered while fixing the same problem are included in this fix; do not defer them with new issues, TODOs, `shortcut:` comments or placeholders for a later batch.
- A fix that is incomplete, unverified or has failing tests must not be merged, and the original issue file must not be moved or deleted. When a complete fix is genuinely impossible, do not start changing code; state the blocker and the needed decision in the existing issue and wait for an answer instead of opening another file.
- Fix verification includes at least the build, test, clippy, format and dependency checks required by the module specification; for old data, add redacted fixtures and round-trip tests; for external protocols, add fake-server replays.
- After the fix, in the same change, move the issue file to `archive/issues/`, remove its row from the `README.md` index, and write still-valid design conclusions back into the module specification or work order; do not leave stale links, status markers or "fixed" copies.
- The same change that moves a file must fix every link to it: work orders, module specifications, other files in `issues/` and other files in `archive/issues/` all point to the new location (for example `../../archive/issues/<file>.md`); do not hide the move by deleting links. Recompute the moved file's own relative links for `archive/issues/` (links to `docs/` become `../../docs/...`, links to files still in `issues/` become `../../issues/...`, and links to files also in `archive/issues/` keep the same-directory form).
- When a work-order task is deleted or renamed, fix every issue link and anchor that points to it in the same change; if the issue is still valid, point its "Suggested next steps" at the task that replaces it instead of leaving a dead task number.
- Modify only your module's crate, module document, work order and fixtures; when another module must change, propose a contract change for that module's owner to handle, and do not edit other people's files along the way.

## Completion check

- Every file in the index exists, and every gap file is registered in the index.
- A file describes exactly one gap, with background, impact, suggested next steps and a closing condition.
- No status, dates, session notes, secrets or duplicated module design content.
- A fix change adds no issue files, and the original issue has been moved into `archive/issues/` and removed from the index in the same change.
- Every relative link and anchor in the repository's Markdown resolves: check each changed file under `docs/`, `issues/`, `archive/` and `crates/` and each file that references it, with no links to moved or deleted files, tasks or sections.
