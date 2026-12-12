# The Anthropic stream drops `redacted_thinking` blocks, so later requests cannot replay them verbatim

Module: providers

## Background

The old version handles Anthropic Messages streams with `@earendil-works/pi-ai` 0.85.1 (`master:apps/server/package.json`, that package's `dist/api/anthropic-messages.js`): when `content_block_start` encounters `redacted_thinking`, it produces a thinking block marked as edited and stores the block's `data` as the signature; when assembling a later request it restores it verbatim as `{"type":"redacted_thinking","data":...}`. Anthropic requires thinking blocks under extended thinking (including empty thinking blocks and `redacted_thinking`) to be sent back verbatim in later requests. The [providers module specification](../docs/architecture/modules/providers.md#text-protocol-acceptance-thresholds) requires that signatures or encrypted reasoning data the protocol requires in later requests be passed back verbatim to the caller as `ReasoningReplay`.

In `crates/providers/src/text.rs`, the Anthropic stream's `content_block_start` handles only `text`, `thinking` and `tool_use`, and other types fall into `_ => {}`; `content_block_stop` emits `TextEvent::ReasoningReplay` only for `thinking` blocks with a signature. On the request side, `anthropic_content` reads only `signature` from `ReasoningReplay.data` and writes it back into a `thinking` block. The synthetic fixture is an ordinary thinking stream constructed from the documentation and does not include `redacted_thinking`.

## Current gap

- Stream parsing does not recognize `redacted_thinking`, does not create a thinking block for it and does not emit `ReasoningReplay`; the block's `data` is dropped.
- `anthropic_content` has no branch that restores replay data as a `redacted_thinking` block; replay data in `MessageBlock::Thinking` is interpreted only as `thinking` plus `signature`.
- No change is needed on the `agent` side: when `crates/agent/src/turn.rs` receives `ReasoningReplay`, it creates a thinking block with `ensure_block` and saves the replay data, so a block without thinking deltas can also be saved.

## Impact

When using an Anthropic model that returns `redacted_thinking` with thinking enabled, a turn containing a tool call lacks that block in the next request. The API may reject the tool loop with a 400, or continue without that reasoning, causing the agent run to fail or the reasoning chain to break. Models that replay only ordinary `thinking` blocks are unaffected. This is a different problem from [the scope and exclusions of reasoning replay are not yet verified](../archive/issues/agent-reasoning-replay-coverage.md): that issue records missing tests on the `agent` side for scoping existing replay data, while here `providers` never produces this kind of replay data.

## Suggested next steps

1. Owned by `providers`. Handle `redacted_thinking` in the Anthropic stream in `crates/providers/src/text.rs`: create a thinking block (without emitting text deltas), emit `ReasoningReplay` at `content_block_stop`, and preserve `data` verbatim as `{"type":"redacted_thinking","data":...}`.
2. `anthropic_content` branches on the replay data's `type`: write `redacted_thinking` back verbatim and keep the existing signature logic for `thinking`; both are replayed only when provider and protocol match.
3. Closing condition: `cargo test -p providers --locked --test text_protocols` passes, with new `anthropic_redacted_thinking_round_trips` (a synthetic stream containing `redacted_thinking`, `thinking` and `tool_use`; assert that the corresponding `ReasoningReplay` appears in the events, and that sending the turn again as history produces a request body containing the unmodified `redacted_thinking` block in its original order).

## Related

- [providers module specification: text protocol acceptance threshold](../docs/architecture/modules/providers.md#text-protocol-acceptance-thresholds)
- [providers work order T3](../docs/migration/tasks/providers.md#t3-text-streams-and-model-catalog)
- [The scope and exclusions of reasoning replay are not yet verified](../archive/issues/agent-reasoning-replay-coverage.md)
- [Real provider protocol recordings and manual integration testing](providers-real-protocol-fixtures.md)
- `crates/providers/src/text.rs`
