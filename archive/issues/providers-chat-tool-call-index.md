# Parallel tool calls without `index` in the Chat Completions stream are merged into one

Module: providers

## Background

The old version handles text requests with `@earendil-works/pi-ai` 0.85.1 (`master:apps/server/package.json`). Its OpenAI Chat Completions stream (`dist/api/openai-completions.js`, `ensureToolCallBlock`) looks up a call by `index` first, then by call `id` when `index` is missing, and creates a new call only when neither is found. The [providers module specification](../../docs/architecture/modules/providers.md#text-protocol-acceptance-thresholds) requires Chat Completions to "associate call IDs by choice and tool index" and to "buffer chunks of interleaved calls independently".

`chat_stream` in `crates/providers/src/text.rs` uses `call.get("index").and_then(Value::as_u64).unwrap_or(0)` as the key into `ChatState::tools`. `chat_completions_assembles_interleaved_tool_arguments` in `crates/providers/tests/text_protocols.rs` covers only streams where every chunk carries `index`, so the branch that defaults to 0 has no case.

## Current gap

- When a chunk lacks `index`, it is always assigned to index 0. Chunks of a second call in the same response overwrite the same `ChatTool`'s `call_id` and `name`, and arguments are appended after the first call's.
- After `ToolCallStarted` has been emitted for the first call, subsequent `ToolCallArguments` and the `ToolCallFinished` at the end use the second call's ID, so events no longer match the block that was started; the concatenated arguments are usually invalid JSON, and `parse_tool_arguments` ends the whole stream with `BadResponse`.
- There is no logic that distinguishes index-less chunks by call ID, and no explicit error for "no index and conflicting IDs".

## Impact

Only OpenAI-compatible services or gateways that omit `index` are affected. When the model issues several parallel tool calls at once, the whole turn fails with `providers.bad_response`, the agent run fails with it, and the user can only retry; text already streamed is kept. Streams with a single call where only the first chunk carries `id` are unaffected. Wrong tool arguments are never executed, and no data is lost; retrying after failure consumes the usage of that request again.

## Suggested next steps

1. Owned by `providers`; change `chat_stream` and `ChatState` in `crates/providers/src/text.rs`: when `index` is present, associate by index; when `index` is absent but a non-empty `id` is present, find or create the call by `id`; when neither is present, assign to the most recently started call; when different `id`s appear on one index, terminate with `BadResponse` instead of silently rewriting.
2. Match the lookup order of the old `ensureToolCallBlock`, and add synthetic SSE samples constructed from the specification without network access.
3. Closing condition: `cargo test -p providers --locked --test integration text_protocols::` passes, with new `chat_completions_separates_tool_calls_without_index` (two calls without `index` and with different `id`s arrive interleaved; assert two `ToolCallStarted` events and two `ToolCallFinished` events with correct arguments), and `chat_completions_rejects_conflicting_ids_on_one_index`.

## Related

- [providers module specification: text protocol acceptance threshold](../../docs/architecture/modules/providers.md#text-protocol-acceptance-thresholds)
- [providers work order T3](../../docs/migration/tasks/providers.md#t3-text-streams-and-model-catalog)
- [Real provider protocol recordings and manual integration testing](../../issues/providers-real-protocol-fixtures.md)
- `crates/providers/src/text.rs`
- `crates/providers/tests/text_protocols.rs`
