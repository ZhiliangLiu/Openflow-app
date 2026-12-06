# 推理回传的范围与排除尚未验证

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/agent/runtime/requests.ts` 已把协议签名与加密推理数据绑定到思考块；模块规格要求 assistant 思考块可选保存 `openflowReasoningReplay { providerId, protocol, connectionRevision, data }`；只对正常结束并提交的块回传，回传前核对当前供应商、协议和连接修订。快照、事件、工具参数、摘要输入和日志必须排除不透明数据。

当前 `crates/agent/src/runtime.rs` 的 `persist_assistant` 已写入该扩展，`build_context` 的 `reasoning_replay` 已核对供应商、协议和连接修订；测试没有覆盖重开会话、切换供应商/协议/连接、失败或取消流、快照与日志排除。

## 当前缺口

- 没有脚本模型捕获下一轮请求，无法断言 replay 是否回传。
- 没有覆盖 `connectionRevision` 改变、同名供应商不同连接、协议不同和 providerId 不同的丢弃行为。
- 没有断言失败/取消的 assistant 块不产生回传数据，也没有断言快照/事件/日志不含 `data`。

## 影响

推理签名或加密数据可能在错误连接中回传，导致供应商拒绝或隐私泄露；也可能在重开后丢失正常回传，造成思考链断裂。当前回归无法发现这些行为变化。

## 建议下一步

1. 按 [AG-12](../docs/migration/tasks/remediation.md#ag-12) 在 `crates/agent/tests/replay.rs` 增加可记录 `TextRequest` 的脚本模型，读取 assistant thinking 的 `openflowReasoningReplay`。
2. 覆盖同供应商同协议重开、切换供应商、切换协议、修改连接修订、失败流、取消流和工具参数；对快照、`AgentEvent` 和日志捕获断言不出现 `data` 原始节点。
3. 收口条件：`cargo test -p agent --locked --test replay` 通过，并对照旧版同一会话的下一轮请求。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- [修复施工单 AG-12](../docs/migration/tasks/remediation.md#ag-12)
- `crates/agent/src/runtime.rs`
- `crates/agent/src/session.rs`
