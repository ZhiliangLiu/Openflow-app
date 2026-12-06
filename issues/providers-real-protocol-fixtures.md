# 真实供应商协议录像与手动联调

模块：providers

## 来龙去脉

三协议夹具按官方文档构造并脱敏，覆盖文本、思考、交错工具分片、用量、结束原因、错误和取消。Rig/genai 候选已放弃，三协议直接建立在 `reqwest` 与 `eventsource-stream` 上。

## 当前缺口

仓库里没有真实供应商的 SSE 录像（`crates/providers/tests/fixtures/` 下没有 `real/`），也没有在实现阶段调用真实端点；回放测试只有合成样本。

## 影响

真实供应商的字段差异、代理行为、限流响应和流结束细节可能和合成样本不同，尤其是 Responses 的推理回传、Anthropic 的 adaptive thinking 和兼容网关的中转行为。

## 建议下一步

1. 由持有真实密钥的维护者对实际使用的供应商各录一次三协议的流，脱敏（删除密钥、账户、请求 ID、提示词与回复正文替换为占位文本，保留事件顺序与字段结构）后放进 `crates/providers/tests/fixtures/real/`。
2. 按 [PRV-8](../docs/migration/tasks/remediation.md#prv-8) 增加回放测试，断言事件序列、用量与结束原因。
3. 真实联调留在手动清单，不进入默认测试；记录每个协议的首事件延迟和失败时的稳定错误码。
4. 收口条件：`cargo test -p providers --locked --test real_replay` 通过且每个协议至少有一份真实录像。

## 相关

- [providers 模块规格](../docs/migration/modules/providers.md)
- [providers 施工单](../docs/migration/tasks/providers.md)
- [修复施工单 PRV-8](../docs/migration/tasks/remediation.md#prv-8)
