# workspace 100,000-entry enumeration, 1 GB reads and alias lookup are unmeasured

Module: workspace

## Background

The module specification requires measuring time and peak memory for enumerating 100,000 directory entries and reading a few ranges of a 1 GB file. Real entry names are obtained through parent directory enumeration and handle identity matching; case or Unicode aliases require multiple enumerations, with cost growing linearly with directory size. The new paginated listing (`list_page`) and stale temporary cleanup (`remove_stale_temporaries`) also traverse large directories.

## Current gap

On macOS there are timing records for 100,000-entry enumeration, exact and alias reads, range reads, paginated listing and stale temporary cleanup, but the old implementation baseline is still unmeasured. `list_page` re-enumerates the entire directory for each page and rescans from before the cursor position, so paging through 100,000 entries is O(n²): a 20-page sample had a median of about 3.4 seconds, extrapolating to about 5.6 minutes for one full paging pass. Whether to cache real names or a directory index by parent directory identity has not been decided.

## Impact

A very large asset directory or project may noticeably slow opening, saving, enumeration and file watching; if the migration plan threshold is exceeded, caching real names or introducing platform primitives is needed, and there is currently no evidence to decide.

## Suggested next steps

1. Per [WS-11](../docs/migration/tasks/remediation.md#ws-11), add the `#[ignore]`-marked benchmark `crates/workspace/tests/performance.rs`, generate a 100,000-entry directory and a 1 GB sparse file on the same macOS device, and measure time and peak memory for enumeration, exact-name read, alias read, range read, `list_page` paging and `remove_stale_temporaries`.
2. Compare with the old baseline (see [migration plan](../docs/migration/MIGRATION_PLAN.md#12-metrics-measure-the-baseline-first-then-set-targets)); when a threshold is exceeded, evaluate caching real names by parent directory identity and add cache invalidation tests.
3. Closing condition: `cargo test -p workspace --release --test integration performance:: -- --ignored --nocapture` passes on macOS and outputs each metric, with the numbers recorded in the PR description.

## Related

- [workspace module specification](../docs/architecture/modules/workspace.md#acceptance-and-tests)
- [workspace work order](../docs/migration/tasks/workspace.md)
- [remediation work order WS-11](../docs/migration/tasks/remediation.md#ws-11)
- [Name resolution implementation](../crates/workspace/src/platform.rs)
- [Directory enumeration tests](../crates/workspace/tests/operations.rs)
