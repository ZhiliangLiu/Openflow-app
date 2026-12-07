# Chat Completions 流中缺少 `index` 的并行工具调用被合并成一个

模块：providers

## 来龙去脉

旧版文本请求由 `@earendil-works/pi-ai` 0.85.1 处理（`master:apps/server/package.json`）。它的 OpenAI Chat Completions 流（该包的 `dist/api/openai-completions.js`，`ensureToolCallBlock`）先按 `index` 查找调用，`index` 缺失时按调用 `id` 查找，都找不到才新建调用。[providers 模块规格](../docs/migration/modules/providers.md#文本协议验收门槛)要求 Chat Completions “按选择和工具索引关联调用 ID”，并“独立缓冲交错调用的分片”。

`crates/providers/src/text.rs` 的 `chat_stream` 用 `call.get("index").and_then(Value::as_u64).unwrap_or(0)` 作为 `ChatState::tools` 的键。`crates/providers/tests/text_protocols.rs` 的 `chat_completions_assembles_interleaved_tool_arguments` 只覆盖每个分片都带 `index` 的流，所以缺省为 0 的分支没有用例。

## 当前缺口

- 分片缺少 `index` 时一律归入索引 0。同一响应中第二个调用的分片会改写同一个 `ChatTool` 的 `call_id` 和 `name`，参数接在第一个调用后面。
- 已为第一个调用发出 `ToolCallStarted` 后，后续 `ToolCallArguments` 和收尾时的 `ToolCallFinished` 使用第二个调用的 ID，事件与已开始的块对不上；拼接后的参数通常不是合法 JSON，`parse_tool_arguments` 以 `BadResponse` 结束整个流。
- 没有按调用 ID 区分无索引分片的逻辑，也没有“无索引且 ID 冲突”时的明确错误。

## 影响

只影响省略 `index` 的 OpenAI 兼容服务或网关。模型一次发起多个并行工具调用时，整轮回答以 `providers.bad_response` 失败，Agent 运行随之失败，用户只能重试；已流出的文本保留。单个调用且只在首个分片带 `id` 的流不受影响。不会执行错误的工具参数，没有数据丢失；失败重试会再次消耗该轮请求的用量。

## 建议下一步

1. 归属 `providers`，修改 `crates/providers/src/text.rs` 的 `chat_stream` 与 `ChatState`：有 `index` 时按索引关联；没有 `index` 但带非空 `id` 时按 `id` 查找或新建调用；两者都没有时归入最近开始的调用；同一索引出现不同 `id` 时以 `BadResponse` 终止，不再静默改写。
2. 对照旧版 `ensureToolCallBlock` 的查找顺序，补充按规格构造的合成 SSE 样本，不联网。
3. 收口条件：`cargo test -p providers --locked --test text_protocols` 通过，新增 `chat_completions_separates_tool_calls_without_index`（两个无 `index`、不同 `id` 的调用交错到达，断言两次 `ToolCallStarted` 与两次参数正确的 `ToolCallFinished`），以及 `chat_completions_rejects_conflicting_ids_on_one_index`。

## 相关

- [providers 模块规格：文本协议验收门槛](../docs/migration/modules/providers.md#文本协议验收门槛)
- [providers 施工单 T3](../docs/migration/tasks/providers.md#t3-文本流与模型目录)
- [真实供应商协议录像与手动联调](providers-real-protocol-fixtures.md)
- `crates/providers/src/text.rs`
- `crates/providers/tests/text_protocols.rs`
