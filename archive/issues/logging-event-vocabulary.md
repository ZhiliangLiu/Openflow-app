# The logging message and field allow-list is hardcoded, so almost all business-crate events are dropped

Module: logging

## Background

`logging` lets only a fixed set through for each event: `safe_message` in `crates/logging/src/redact.rs` has only 9 English phrases, `safe_number_field` has only 11 numeric fields, and `text_field_name` has only `task_id`, `session_id`, `project_id`, `state`, `status` and the three `error.*` fields. Messages outside the set become `log event`, and fields are dropped (`FieldVisitor` in `crates/logging/src/layer.rs`). This is done so that redaction does not depend on callers being diligent.

The module specification now writes the vocabulary into the contract: every crate publishes `LOG_EVENTS`, `app` injects them through `LogConfig::with_events`, and a new `agent_run_id` field is added, see [event vocabulary](../../docs/architecture/modules/logging.md#event-vocabulary). The old version had no structured logging (`master:apps/desktop/src/bootstrap.ts` only wraps `console`) and no field names to reuse.

## Current gap

- `LogEvents`, `LogConfig::with_events` and `LogError::InvalidEvents` do not exist, so the vocabulary cannot be extended.
- Messages currently emitted by business crates are not among the 9 phrases: the `logging::<level>!` calls in `crates/connectors` (87), `crates/workspace` (21), `crates/providers` (18), `crates/canvas` (17), `crates/agent` (16) and `crates/app` (9) all become `log event`, including messages such as `application started`, `a2a card fetched` and `agent run started`.
- Fields carried by these calls, such as `provider`, `phase`, `binding`, `operation`, `models` and `provider_id`, are not on the list and are dropped.
- `crates/agent/src/runtime.rs` logs agent runs with `run_id = %run_id`; `run_id` is not on the list and is dropped, and the `agent_run_id` field does not exist.
- The writer thread's summary record uses the free text `log delivery losses` (`crates/logging/src/writer.rs`) rather than an event name.

## Impact

Business events in the log panel and diagnostic bundle retain only the level, target and a fixed placeholder message, so they cannot be searched by event or used to locate problems by agent run. No content leaks, but the logs are almost worthless for troubleshooting.

## Suggested next steps

1. Add `LogEvents`, `LogConfig::with_events` and `InvalidEvents` to `logging`, allow messages and numeric fields per the vocabulary in `redact.rs` and `layer.rs`, add the `agent_run_id` text field, and change the summary record to the built-in event `logging.delivery_losses` (see LOG-1, LOG-2, LOG-4).
2. Have each business crate publish `LOG_EVENTS` and change messages at call sites to event names; the per-crate changes are carried by [LOG-9](../../docs/migration/tasks/remediation.md#log-9), with `app` injecting the full vocabulary.
3. Closing condition: `cargo test -p logging --locked` passes the tests for vocabulary allow, reject and `agent_run_id` shape; in the `app` integration test, start and save events and use `LogHandle::query` to retrieve the registered event names and numeric fields.

## Related

- [logging module specification › event vocabulary](../../docs/architecture/modules/logging.md#event-vocabulary)
- [logging work order](../../docs/migration/tasks/logging.md)
- Fix tasks: [LOG-1](../../docs/migration/tasks/remediation.md#log-1), [LOG-2](../../docs/migration/tasks/remediation.md#log-2), [LOG-4](../../docs/migration/tasks/remediation.md#log-4)
- [Redaction implementation](../../crates/logging/src/redact.rs), [collection layer](../../crates/logging/src/layer.rs)
- [agent log redaction gap](agent-logging-redaction.md)
