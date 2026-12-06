# 真实供应商协议录像与手动联调

模块：providers

## 来龙去脉

三协议夹具按官方文档构造并脱敏，覆盖文本、思考、交错工具分片、用量、结束原因、错误和取消。仓库里没有真实供应商的 SSE 录像，也没有在实现阶段调用真实端点；Rig/genai 候选已放弃，三协议直接建立在 `reqwest` 与 `eventsource-stream` 上。

## 影响

真实供应商的字段差异、代理行为、限流响应和流结束细节可能和合成样本不同，尤其是 Responses 的推理回传、Anthropic 的 adaptive thinking 和兼容网关的中转行为。

## 建议下一步

用实际使用的供应商各录一次脱敏流，放进 `crates/providers/tests/fixtures/`，补回放测试；真实供应商联调保留在手动清单，不进入 CI。记录每个协议的首事件延迟和失败时的稳定错误码。

## 相关

- [providers 模块规格](../docs/migration/modules/providers.md)
- [providers 施工单](../docs/migration/tasks/providers.md)
