# Anthropic 工具结果总写入首个文本块，文本为空时也写

模块：providers

## 来龙去脉

旧版由 `@earendil-works/pi-ai` 0.85.1 组装 Anthropic Messages 请求（`master:apps/server/package.json`，该包 `dist/api/anthropic-messages.js` 的 `convertToolResult` 与 `convertContentBlocks`）：工具结果只有文本时以字符串作为 `content`；含图片时用内容块数组，没有文本则补一个占位文本块；assistant 消息里只含空白的文本块直接跳过。因此旧版从不发送空的 `{"type":"text","text":""}` 块。

`crates/providers/src/text.rs` 的 `anthropic_messages` 处理 `MessageRole::Tool` 时，对每个 `MessageBlock::ToolResult` 都先写 `json!({ "type": "text", "text": text })`，再追加图片；`anthropic_content` 对 `MessageBlock::Text` 也不检查是否为空。合成夹具里的工具结果都带非空文本，所以这条路径没有用例。

## 当前缺口

- 工具只返回图片，或执行成功但没有输出时，`tool_result.content` 的第一个元素是空文本块。
- assistant 消息中的空 `MessageBlock::Text` 同样原样投影为空文本块。
- 没有核对 Anthropic Messages API 是否接受 `tool_result` 内及 assistant 消息中的空文本块，也没有对应的请求体断言。

## 影响

如果 API 拒绝空文本块，Anthropic 协议的工具循环会在下一次请求时以 400 失败，Agent 运行以供应商错误结束，同一会话每次重试都会失败，直到相关工具结果被移出上下文。OpenAI 两种协议不受影响。是否真的被拒尚未对照官方文档和真实端点确认，这一点也是本缺口的一部分。

## 建议下一步

1. 对照 Anthropic Messages API 与工具使用文档确认空文本块的处理；能取得真实端点时按 [真实供应商协议录像与手动联调](providers-real-protocol-fixtures.md) 的方式录一次只返回图片的工具结果。
2. 无论是否被拒，都改为与旧版一致的投影：在 `anthropic_messages` 中文本为空时不写文本块；无文本也无图片时以空字符串作为 `content`；只有图片时按旧版补占位文本或只发图片块（以第 1 步结论为准）。`anthropic_content` 跳过空文本块。
3. 收口条件：`cargo test -p providers --locked --test text_protocols` 通过，新增 `anthropic_tool_result_omits_empty_text_block`（捕获请求体，断言无文本、只有图片、文本加图片三种工具结果都不含空文本块）与 `anthropic_assistant_skips_empty_text`。

## 相关

- [providers 模块规格：文本协议验收门槛](../docs/migration/modules/providers.md#文本协议验收门槛)
- [providers 施工单 T3](../docs/migration/tasks/providers.md#t3-文本流与模型目录)
- [真实供应商协议录像与手动联调](providers-real-protocol-fixtures.md)
- `crates/providers/src/text.rs`
