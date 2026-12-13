# Generation-speed statistics lack the real decode duration

Module: agent

## Background

The old `master:apps/server/src/agent/runtime/sessions.ts` `getAgentStats` read `openflowTiming { outputTokens, decodeMs }` and computed `tokensPerSecond` from the time between the first text delta and the end of generation; `runtime/index.ts` recorded it only when there was a first content delta.

Today `crates/agent`'s `persist_assistant` appends `openflowTiming` on every turn, but `decodeMs` is always 0; `compute_stats` therefore never produces `tokens_per_second`.

## Current gap

- `model_turn` does not record the time of the first text/thinking delta, nor pass the stream end time to `persist_assistant`.
- `openflowTiming`'s `decodeMs` is always 0, and `AgentStats::tokens_per_second` is always `None`.
- Cancellation, empty output and tool-call-only turns are not covered.

## Impact

The UI's tokens/s statistic is unavailable, and performance acceptance cannot be compared with the old version; timing records in historical sessions also cannot reflect the real generation speed.

## Suggested next steps

1. In [AG-5](../../docs/migration/tasks/remediation.md#ag-5), `consume_turn` records the monotonic time of the first content delta, and computes `decode_ms` and this turn's output tokens when the stream ends.
2. Pass the timing to `persist_assistant`, appending `openflowTiming` only when `output > 0` and `decode_ms > 0`; do not write zero-duration records on cancellation or empty output; keep reading and accumulating old records.
3. Use a scripted stream with a controllable clock to cover first-token latency, a long stream, cancellation, empty output and tool-call-only turns.
4. Closing condition: `cargo test -p agent --locked --test integration retry::timing` passes, and it asserts that the snapshot's `tokens_per_second` is non-empty.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- [remediation work order AG-5](../../docs/migration/tasks/remediation.md#ag-5)
- `master:apps/server/src/agent/runtime/sessions.ts`
- `crates/agent/src/runtime.rs`
