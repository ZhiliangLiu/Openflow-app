# Retrying transient failures of read-only requests

Module: providers

## Background

The module specification requires read-only operations such as quotes, balance and text model lists to retry transient network errors, 429 and 5xx at most twice; each operation has an overall deadline (30 seconds for model lists, 8 seconds for quotes, 20 seconds for balance, corresponding to `master:apps/server/src/utils/ai/models.ts` and `utils/media/billing.ts`), `Retry-After` is capped at the remaining deadline, and cancellation terminates at any time.

## Current gap

Read-only paths have no unified retry: `list_models` in `text.rs` sends a single request with a 30-second timeout, and quotes and balance in templates and built-in adapters each issue their own HTTP request; there is no shared deadline and `Retry-After` handling.

## Impact

Network jitter or short provider rate limiting shows up directly as failure, and price alerts and balance queries are less available than in the old version.

## Suggested next steps

1. [PRV-1](../../docs/migration/tasks/remediation.md#prv-1) adds a shared read-only retry helper `src/readonly.rs`: backoff start, two retries, overall deadline, `Retry-After` not exceeding the remaining deadline, cancellation.
2. [PRV-3](../../docs/migration/tasks/remediation.md#prv-3) wires it into `list_models`, and [PRV-4](../../docs/migration/tasks/remediation.md#prv-4) wires it into template quotes and balance.
3. Use `wiremock` to cover success on the first attempt, success after two, deadline exhaustion, cancellation, persistent 5xx and `Retry-After` exceeding the deadline.
4. Closing condition: the cases above pass in `cargo test -p providers --locked`.

## Related

- [providers module specification](../../docs/architecture/modules/providers.md)
- [providers work order](../../docs/migration/tasks/providers.md)
- [remediation work order PRV-1](../../docs/migration/tasks/remediation.md#prv-1)
- [remediation work order PRV-3](../../docs/migration/tasks/remediation.md#prv-3)
- [remediation work order PRV-4](../../docs/migration/tasks/remediation.md#prv-4)
