# Real provider protocol recordings and manual integration testing

Module: providers

## Background

The three-protocol fixtures are constructed from official documentation and redacted, covering text, thinking, interleaved tool chunks, usage, finish reasons, errors and cancellation. The Rig/genai candidate was abandoned, and the three protocols are built directly on `reqwest` and `eventsource-stream`.

## Current gap

The repository has no SSE recordings from real providers (there is no `real/` under `crates/providers/tests/fixtures/`), and no real endpoint was called during implementation; replay tests use only synthetic samples.

## Impact

Real provider field differences, proxy behavior, rate-limit responses and stream-end details may differ from synthetic samples, especially Responses reasoning replay, Anthropic adaptive thinking and the relay behavior of compatible gateways.

## Suggested next steps

1. Have a maintainer with real keys record one stream for each of the three protocols per provider actually used, redact them (remove keys, accounts and request IDs, replace prompts and reply bodies with placeholder text, preserve event order and field structure), and place them under `crates/providers/tests/fixtures/real/`.
2. Per [PRV-8](../docs/migration/tasks/remediation.md#prv-8), add replay tests asserting the event sequence, usage and finish reason.
3. Keep real integration testing on the manual checklist, not in the default tests; record first-event latency per protocol and the stable error code on failure.
4. Closing condition: `cargo test -p providers --locked --test real_replay` passes and each protocol has at least one real recording.

## Related

- [providers module specification](../docs/architecture/modules/providers.md)
- [providers work order](../docs/migration/tasks/providers.md)
- [remediation work order PRV-8](../docs/migration/tasks/remediation.md#prv-8)
