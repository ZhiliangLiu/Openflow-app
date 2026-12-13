# Anthropic tool results always write a leading text block, even when the text is empty

Module: providers

## Background

The old version assembles Anthropic Messages requests with `@earendil-works/pi-ai` 0.85.1 (`master:apps/server/package.json`, `convertToolResult` and `convertContentBlocks` in that package's `dist/api/anthropic-messages.js`): when a tool result has only text, the text string is used as `content`; when it contains images, a content block array is used, with a placeholder text block added when there is no text; text blocks containing only whitespace in assistant messages are skipped. The old version therefore never sends an empty `{"type":"text","text":""}` block.

When `anthropic_messages` in `crates/providers/src/text.rs` handles `MessageRole::Tool`, it first writes `json!({ "type": "text", "text": text })` for every `MessageBlock::ToolResult` and then appends images; `anthropic_content` also does not check `MessageBlock::Text` for emptiness. Tool results in the synthetic fixtures all carry non-empty text, so this path has no case.

## Current gap

- When a tool returns only images, or succeeds with no output, the first element of `tool_result.content` is an empty text block.
- Empty `MessageBlock::Text` in assistant messages is likewise projected as an empty text block.
- There is no check of whether the Anthropic Messages API accepts empty text blocks inside `tool_result` or in assistant messages, and no corresponding request-body assertion.

## Impact

If the API rejects empty text blocks, the tool loop over the Anthropic protocol fails with a 400 on the next request, the agent run ends with a provider error, and every retry of the same session fails until the affected tool result leaves the context. The two OpenAI protocols are unaffected. Whether rejection actually happens has not been confirmed against the official documentation and a real endpoint, and that is part of this gap.

## Suggested next steps

1. Confirm empty-text-block handling against the Anthropic Messages API and tool-use documentation; when a real endpoint is available, record a tool result that returns only images once, following [real provider protocol recordings and manual integration testing](../../issues/providers-real-protocol-fixtures.md).
2. Whether or not it is rejected, project it the way the old version does: in `anthropic_messages`, do not write a text block when the text is empty; when there is neither text nor image, use an empty string as `content`; when there are only images, add a placeholder text or send only image blocks as the old version does (per the conclusion from step 1). `anthropic_content` skips empty text blocks.
3. Closing condition: `cargo test -p providers --locked --test integration text_protocols::` passes, with new `anthropic_tool_result_omits_empty_text_block` (capture the request body and assert that none of the three tool results — no text, images only, text plus images — contains an empty text block) and `anthropic_assistant_skips_empty_text`.

## Related

- [providers module specification: text protocol acceptance threshold](../../docs/architecture/modules/providers.md#text-protocol-acceptance-thresholds)
- [providers work order T3](../../docs/migration/tasks/providers.md#t3-text-streams-and-model-catalog)
- [Real provider protocol recordings and manual integration testing](../../issues/providers-real-protocol-fixtures.md)
- `crates/providers/src/text.rs`
