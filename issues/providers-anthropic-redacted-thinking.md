# Anthropic 流丢弃 `redacted_thinking` 块，后续请求无法原样回传

模块：providers

## 来龙去脉

旧版由 `@earendil-works/pi-ai` 0.85.1 处理 Anthropic Messages 流（`master:apps/server/package.json`，该包 `dist/api/anthropic-messages.js`）：`content_block_start` 遇到 `redacted_thinking` 时生成一个标记为已编辑的思考块，把块的 `data` 存为签名；组装后续请求时把它还原为 `{"type":"redacted_thinking","data":...}` 原样回传。Anthropic 要求扩展思考下的思考块（包括空思考块和 `redacted_thinking`）在后续请求中原样传回。[providers 模块规格](../docs/migration/modules/providers.md#文本协议验收门槛)规定，协议要求后续请求回传的签名或加密推理数据用 `ReasoningReplay` 原样交给调用方。

`crates/providers/src/text.rs` 中 Anthropic 流的 `content_block_start` 只处理 `text`、`thinking`、`tool_use`，其余类型落入 `_ => {}`；`content_block_stop` 只对带签名的 `thinking` 块发出 `TextEvent::ReasoningReplay`。请求侧 `anthropic_content` 只从 `ReasoningReplay.data` 读取 `signature` 并写回 `thinking` 块。合成夹具是按文档构造的普通思考流，没有包含 `redacted_thinking`。

## 当前缺口

- 流解析不识别 `redacted_thinking`，不为它创建思考块，也不发出 `ReasoningReplay`，块的 `data` 被丢弃。
- `anthropic_content` 没有把回传数据还原为 `redacted_thinking` 块的分支；`MessageBlock::Thinking` 的回传数据只按 `thinking` 加 `signature` 解释。
- `agent` 侧无需改动：`crates/agent/src/turn.rs` 收到 `ReasoningReplay` 时用 `ensure_block` 建立思考块并保存回传数据，没有思考增量的块也能保存。

## 影响

使用会返回 `redacted_thinking` 的 Anthropic 模型并开启思考时，含工具调用的回合在下一次请求中缺少该块。API 可能以 400 拒绝工具循环，也可能在没有这段推理的情况下继续，导致 Agent 运行失败或推理链断裂。只回传普通 `thinking` 块的模型不受影响。这与 [推理回传的范围与排除尚未验证](agent-reasoning-replay-coverage.md) 是不同的问题：那里记录 `agent` 侧对已有回传数据的范围核对缺测试，这里是 `providers` 从未产生这类回传数据。

## 建议下一步

1. 归属 `providers`。在 `crates/providers/src/text.rs` 的 Anthropic 流中处理 `redacted_thinking`：建立思考块（不发文本增量），在 `content_block_stop` 发出 `ReasoningReplay`，`data` 原样保存 `{"type":"redacted_thinking","data":...}`。
2. `anthropic_content` 按回传数据的 `type` 分支：`redacted_thinking` 原样写回，`thinking` 保持现有签名逻辑；两者都只在供应商与协议一致时回传。
3. 收口条件：`cargo test -p providers --locked --test text_protocols` 通过，新增 `anthropic_redacted_thinking_round_trips`（合成流含 `redacted_thinking`、`thinking` 与 `tool_use`，断言事件中出现对应的 `ReasoningReplay`，并断言把该轮作为历史再次请求时请求体按原顺序包含未修改的 `redacted_thinking` 块）。

## 相关

- [providers 模块规格：文本协议验收门槛](../docs/migration/modules/providers.md#文本协议验收门槛)
- [providers 施工单 T3](../docs/migration/tasks/providers.md#t3-文本流与模型目录)
- [推理回传的范围与排除尚未验证](agent-reasoning-replay-coverage.md)
- [真实供应商协议录像与手动联调](providers-real-protocol-fixtures.md)
- `crates/providers/src/text.rs`
