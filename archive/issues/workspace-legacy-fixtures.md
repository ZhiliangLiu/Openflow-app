# workspace's legacy settings and project bundles only have synthetic fixtures

Module: workspace

## Background

`master` does not track users' `settings.json` or project directories. `workspace`'s legacy-format tests use `crates/workspace/tests/fixtures/legacy-settings.json` and `legacy-project.zip`, both redacted samples synthesized from `master`'s `conf` format and project layout, and [acceptance](../../docs/architecture/modules/workspace.md#acceptance-and-tests) is written against them.

## Current gap

There are no settings files or project bundles produced by the old version's write code. Unknown top-level keys in legacy settings, extra fields in `stores["openflow.projectList"]`, `sceneList`, and edge entries and permission/timestamp combinations in legacy project ZIPs have not been verified against the bytes actually written by the old version; `conf` serialization details (indentation, key order) are only inferred.

## Impact

Real user settings or project bundles may contain shapes the synthetic fixtures do not: failure to open, loss of unknown fields, a rewritten project list, or ZIP import rejecting valid legacy entries.

## Suggested next steps

1. Per the steps in [WS-10](../../docs/migration/tasks/remediation.md#ws-10), write settings files in a `master` worktree using the old `conf` package, and generate project ZIPs with the old `fflate` packaging flow, with all paths and content fictional.
2. Put the generated files into new files under `crates/workspace/tests/fixtures/`, and re-run the settings round-trip, project list, ZIP extraction and name-collision tests.
3. Closing condition: `cargo test -p workspace --locked --test integration -- settings:: archive::` passes with the new fixtures, and the PR description states the generation commands, redaction method and uncovered legacy fields.

## Related

- [workspace module specification](../../docs/architecture/modules/workspace.md#acceptance-and-tests)
- [workspace work order](../../docs/migration/tasks/workspace.md)
- [remediation work order WS-10](../../docs/migration/tasks/remediation.md#ws-10)
- [Legacy settings fixture](../../crates/workspace/tests/fixtures/legacy-settings.json)
- [Legacy project bundle fixture](../../crates/workspace/tests/fixtures/legacy-project.zip)
