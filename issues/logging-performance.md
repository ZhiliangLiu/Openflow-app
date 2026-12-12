# logging has not measured GPUI production load, queue saturation or slow-disk latency

Module: logging

## Background

Log writing must not block the UI or make the operation it records fail. The module specification requires measuring production call latency, peak queue size and GPUI input latency in four modes — logging disabled, normal high frequency, queue saturation and writer thread blocked — and measuring keyword and project filter queries on 7-day-retained data.

## Current gap

There is no production load data after `app`/GPUI integration, and no latency or memory records for queue saturation, slow disks, shutdown waits or lagging subscribers. Keyword `LIKE` query latency on 7-day-retained data is also unmeasured, so whether FTS5 is needed cannot be judged. Existing tests verify behavior, not performance.

## Impact

High-frequency logging or a slow disk may drop UI frames, grow the queue without bound or time out shutdown; whether the bounded queue and drop policy meet the migration plan's performance threshold cannot be judged.

## Suggested next steps

1. Per the LOG-7 command, measure production call latency, peak queue size, drop count, flush and shutdown deadline in the first three modes and the writer-blocked mode in `logging`'s own tests.
2. GPUI input-to-paint latency is measured by the verification task after `app` and `ui` integration; this issue closes only after its results are written into acceptance.
3. Measure latency and memory for keyword `LIKE` and `project_id` filtering on 7-day-retained data, and evaluate FTS5 or an index when the query budget is exceeded.
4. Compare with the migration plan baseline, and adjust the queue, batch commit or drop policy when a threshold is exceeded.
5. Closing condition: the LOG-7 command passes and its data is written into acceptance; GPUI input latency data is written into acceptance.

## Related

- [logging module specification](../docs/architecture/modules/logging.md#acceptance-and-testing)
- [logging work order](../docs/migration/tasks/logging.md)
- Fix task: [LOG-7](../docs/migration/tasks/remediation.md#log-7)
- [Writer thread implementation](../crates/logging/src/writer.rs)
- [Migration plan performance thresholds](../docs/migration/MIGRATION_PLAN.md#12-metrics-measure-the-baseline-first-then-set-targets)
