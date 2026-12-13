# A2A run responses and SSE events have no 8 MiB limit before parsing

Module: connectors

## Background

The module specification requires a single response and a single SSE event to be no larger than 8 MiB after decompression, the same rule as MCP. `a2a-client-lf 0.3.0`'s `Transport` trait and `ServiceParams` are public, but its `wire` module is private, `JsonRpcTransport` and `RestTransport` read responses in full, and the SSE parser accumulates bytes up to the event boundary with no size hook, so wrapping them cannot limit reads. Today `build_transport` in `crates/connectors/src/a2a.rs` uses these two transports directly, limiting only the Card to 2 MiB, artifacts to 128 items and projected text to 16000 UTF-16 units.

## Current gap

- There is no custom `BoundedA2aTransport`: response bodies are not read as a stream, so a single response or SSE event over 8 MiB is allocated and parsed by the SDK first.
- There is no path for "stop reading after exceeding the limit, call `GetTask` once when the task ID is known, otherwise `ResultUnknown`, and do not resend the user message".
- `crates/connectors/tests/a2a.rs` has no cases for oversized responses and oversized events.

## Impact

A malicious or misbehaving remote can make the app process allocate huge memory for one response, at worst exhausting memory; the impact is limited to the A2A remote team feature, with no risk of local data loss.

## Suggested next steps

1. Per [bounded transport](../../docs/architecture/modules/connectors.md#bounded-transport), implement `BoundedA2aTransport` in `crates/connectors/src/a2a.rs`, implemented by [remediation `CN-4`](../../docs/migration/tasks/remediation.md#cn-4).
2. Closing condition: `cargo test -p connectors --locked --test integration a2a::` passes `rejects_oversized_response_and_event`, asserting that after exceeding the limit `GetTask` is issued only once and the user message is sent only once.

## Related

- [connectors module specification](../../docs/architecture/modules/connectors.md#a2a-remote-teams)
- [connectors work order](../../docs/migration/tasks/connectors.md#t4-implement-the-a2a-remote-team-client)
- [remediation CN-4](../../docs/migration/tasks/remediation.md#cn-4)
- `crates/connectors/src/a2a.rs`
