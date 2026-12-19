# AGENTS.md

Openflow is being rewritten as a native desktop app in Rust with GPUI. All Rust work lands on the
`rust` branch; `master` holds the previous TypeScript/Vue version and is the reference for behavior
and data formats. See [docs/README.md](docs/README.md) and [docs/migration/MIGRATION_PLAN.md](docs/migration/MIGRATION_PLAN.md).

Conventions for Rust code under `crates/` and `library/`, including GPUI usage, testing and build commands, live in [crates/AGENTS.md](crates/AGENTS.md).

UI work (anything that changes what the app looks like or how it is operated) reads [crates/ui/AGENTS.md](crates/ui/AGENTS.md) first and loads the `openflow-ui` skill (`.agents/skills/openflow-ui/SKILL.md`).

Skill work (changes under `resources/skills/`) reads [resources/skills/AGENTS.md](resources/skills/AGENTS.md) first.

# Workflow

* Do all code changes in a git worktree, never in the primary checkout.
* After a worktree's branch is merged into its target branch, remove the worktree. Remove with `--force` only when the user confirms discarding uncommitted or untracked files.
* Build output fills the disk fast: one worktree's `target/` reaches 50–70 GB. Delete `target/debug` as soon as that worktree's builds and screenshots have been checked, remove merged worktrees right away instead of at the end of a run, and check free disk space before starting a build.
* Split independent work across subagents instead of doing it sequentially; keep work that touches the same files in one agent.
* After every code change, run the `code-review-skill` skill on the diff and address its findings before reporting back.
* Whenever a new user-facing feature is added or an existing feature, UI flow, shortcut, or setting is modified, update the bilingual product user guide under `docs/user-guide/` (`en/` and `zh-CN/`) in the same change, following [docs/user-guide/AGENTS.md](docs/user-guide/AGENTS.md).

# Build and verification

* The only required local automated check is `./scripts/build.sh` (`cargo build --workspace --locked`); a successful build clears the automated merge gate. Do not routinely run tests, `cargo fmt` or Clippy, and do not wait for CI; run them only when the user asks.
* Keep tests for behavior changes and update the tests your change breaks; keep the code review and user guide rules above. A successful build is not a test pass: never report it as one.
* `.github/workflows/rust-tests.yaml` is not a merge gate: it runs `cargo test --workspace --locked --no-fail-fast` on a schedule at 00:00 and 12:00 UTC only after the default branch contains the file, and it does not run Clippy.

# Asking questions

* Put every question to the user as option cards (`question` tool), never as a prose list of choices in the reply. Fall back to open-ended wording only when the answer is a free-form value with no meaningful options.
* Keep the `label` to a few words. The `description` must state the pros, the cons, and whether the option fixes the root cause or only mitigates the symptom.

# Writing and review

* Write documentation and PR descriptions for their eventual reader, not for the current agent conversation. Do not leak conversation, prompt or iteration history into code, docs or PR text.
* PR titles: clear, correctly capitalized and imperative, no trailing punctuation. Inspect previous PR titles and match their style. Mark AI-generated portions when submitting.
* Every PR review presents conclusions in this order: (1) the PR's purpose and scope, (2) whether the requirement and approach are reasonable, (3) concrete findings, then validation performed and its limitations. Order findings by severity, cite files and lines, and number them.

# Rules hygiene

This file is read by every agent session. Keep it high-signal.

* Do not edit `AGENTS.md` inline during normal feature or fix work. If you find a non-obvious pattern, propose it under a "Suggested AGENTS.md additions" heading in the PR description.
* New rules must be non-obvious, repeatedly encountered and specific enough to act on. Rules for a single crate belong in that crate's own `AGENTS.md`.
* Describe traps to avoid, not maps to follow: do not document module layout or data flow that the code already shows.
