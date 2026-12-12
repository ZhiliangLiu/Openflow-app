# logging queries cannot filter by project

Module: logging

## Background

The `logs.project_id` column and `LogRecord::project_id()` already exist, and `project_id` in events and spans is written to that column. The module specification defines `LogQuery::with_project_id`; see [contract](../../docs/architecture/modules/logging.md#public-interface).

## Current gap

`LogQuery` (`crates/logging/src/contracts.rs`) has no `project_id` field or builder, and `query` in `database.rs` filters only `task_id`, `session_id` and `run_id`. The `logs` table has no indexes on `task_id`, `session_id` or `project_id`, and query times filtering by them are not measured.

## Impact

The log panel cannot show only the current project's logs; when multiple projects run in parallel, keyword search is the only substitute.

## Suggested next steps

1. LOG-1 adds `with_project_id`, and LOG-4 adds `project_id = ?` to the `query` filter list.
2. Measure query time together with LOG-7 in [logging-performance](../../issues/logging-performance.md), and evaluate indexes only if the budget is exceeded.
3. Closing condition: in `cargo test -p logging --locked`, records from two projects are queried separately by `with_project_id`, and pagination remains correct when combined with other filters.

## Related

- [logging module specification › contract](../../docs/architecture/modules/logging.md#public-interface)
- [logging work order](../../docs/migration/tasks/logging.md)
- Fix tasks: [LOG-1](../../docs/migration/tasks/remediation.md#log-1), [LOG-4](../../docs/migration/tasks/remediation.md#log-4)
- [Query implementation](../../crates/logging/src/database.rs)
