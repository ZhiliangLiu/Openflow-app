# logging's OPENFLOW_LOG takes effect only at initialization, and an invalid value makes initialization fail

Module: logging

## Background

The module specification requires the filter rule priority to be a valid `OPENFLOW_LOG`, then `LogConfig::with_filter`, then defaults; while the environment variable is in effect, `set_filter` returns `FilterPinned`; an invalid environment variable is ignored and reported; see [filter rule precedence](../../docs/architecture/modules/logging.md#filter-rule-precedence). The old version had no filter settings.

## Current gap

- `init` in `crates/logging/src/handle.rs` reads `OPENFLOW_LOG` and parses it with `filter(&directives)?`; when the environment variable is invalid, `init` returns `InvalidFilter` and logging is entirely unavailable.
- `set_filter` unconditionally reloads the filter, so rules set by the environment variable are overwritten by interface settings.
- There is no `LogError::FilterPinned`, `FilterSource` or `LogStatus::filter_source()`.

## Impact

A typo in the environment variable makes the app run with no logging; rules pinned by a developer through the environment variable are silently changed by the interface, and investigation results are not reproducible.

## Suggested next steps

1. LOG-1 adds `FilterPinned`, `FilterSource` and `LogStatus::filter_source`.
2. LOG-3 changes `init` and `set_filter`, and exposes the source in `status()`.
3. Closing condition: the subprocess tests in `cargo test -p logging --locked --test integration logging::` cover a valid environment variable taking priority, an invalid environment variable being ignored with `init` succeeding, `set_filter` returning `FilterPinned` with the old rules unchanged, and `set_filter` taking effect when the environment variable is unset.

## Related

- [logging module specification › filter rule precedence](../../docs/architecture/modules/logging.md#filter-rule-precedence)
- [logging work order](../../docs/migration/tasks/logging.md)
- Fix tasks: [LOG-1](../../docs/migration/tasks/remediation.md#log-1), [LOG-3](../../docs/migration/tasks/remediation.md#log-3)
- [Initialization implementation](../../crates/logging/src/handle.rs)
