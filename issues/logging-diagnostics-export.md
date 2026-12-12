# Diagnostic export cost, memory and cancellation near the capacity threshold are unverified

Module: logging

## Background

Diagnostic export reads logs and database state in batches and outputs a directory without compression. The module specification has decided the export location, record limit (default 100,000, maximum 1,000,000), cancellation between batches and absence of a progress stream, see [diagnostic export](../docs/architecture/modules/logging.md#diagnostics-export); the gap between the code and that design is recorded in [logging-export-contract](../archive/issues/logging-export-contract.md). Whether the default limit is appropriate depends on measurement.

## Current gap

For a log database near the capacity threshold (about 500 MB), export time and peak memory have not been measured, nor has the behavior of the record limit and cancellation at that scale.

## Impact

Exporting a large log may use too much memory or take too long; without data, the default record limit and cancellation response time cannot be confirmed.

## Suggested next steps

1. Build a log database of about 500 MB per the LOG-6 command, and measure export time, peak memory and output size at the default and maximum limits.
2. Measure the response time of cancelling mid-export, and verify that the original log database is unchanged after a full disk or interruption.
3. When the results miss the LOG-6 targets, adjust the default record limit and update the module specification.
4. Closing condition: the LOG-6 command passes on macOS and Linux, and the measurements are written into the performance row of the module specification's acceptance.

## Related

- [logging module specification](../docs/architecture/modules/logging.md#open-questions)
- [logging work order](../docs/migration/tasks/logging.md)
- Fix task: [LOG-6](../docs/migration/tasks/remediation.md#log-6)
- [Diagnostic export implementation](../crates/logging/src/diagnostics.rs)
