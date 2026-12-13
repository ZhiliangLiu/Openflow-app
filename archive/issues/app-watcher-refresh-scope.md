# File watching refreshes all open canvases for every change and ignores case rules

Module: app

## Background

The specification requires a path notification to affect only open canvases at an equal or descendant path; changes under `.agent` and `assets` are ignored (unless an open canvas is inside them); an unmatched notification does not trigger a read; only a rescan checks all canvases; and path comparison follows the filesystem's case rules. Today `watch_project` in `crates/app/src/project.rs` refreshes all open canvases when `PathChanged` matches no canvas, and compares with the case-sensitive `Path::starts_with`.

## Current gap

- When an agent run writes `.agent` session files, every event re-reads all open canvases.
- Paths that differ only in case are treated as non-matching on macOS/Windows and trigger a full refresh.

## Impact

While an agent is active, this produces many pointless reads and revision comparisons, increasing disk and CPU load, and may also produce false external-change prompts.

## Suggested next steps

1. Per the watch scope rules in [project opening and locks](../../docs/architecture/modules/app.md#project-opening-and-locks), implemented by [remediation `APP-4`](../../docs/migration/tasks/remediation.md#app-4).
2. Closing condition: `cargo test -p app --locked --test integration project_scope::` asserts that `.agent` changes do not trigger canvas reads, paths differing in case are equivalent, and only a rescan refreshes everything.

## Related

- [app module specification](../../docs/architecture/modules/app.md#saving-and-conflicts)
- [app work order](../../docs/migration/tasks/app.md)
- [remediation APP-4](../../docs/migration/tasks/remediation.md#app-4)
- `crates/app/src/project.rs`
