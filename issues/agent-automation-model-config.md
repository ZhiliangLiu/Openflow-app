# 自动化运行使用固定协议与上下文上限

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/agent/runtime/automations.ts` 的 `execute` 通过 `getAgentModelConfiguration(providerId, modelId, thinkingLevel)` 解析当次运行的供应商连接、协议、上下文窗口和输出上限；自动化记录只保存 `providerId`、`modelId` 和可选 `thinkingLevel`。

当前 `crates/agent/src/automation.rs` 的 `run_options` 在记录缺少 `protocol` 时固定使用 `openai-completions`，并把上下文窗口和最大输出分别写死为 `262144` 和 `32768`。`AutomationInput` 新增了可选 `protocol`，但没有接入真实的模型上限解析。

## 当前缺口

- Anthropic Messages 和 OpenAI Responses 供应商的自动化会按错误的协议请求。
- 上下文窗口和输出上限不使用供应商配置或内置模型目录，压缩和截断行为与旧版不一致。
- `app` 保存自动化时没有强制写入已解析协议，旧记录仍走默认值。

## 影响

使用非 OpenAI Chat Completions 协议的定时任务会请求失败或行为异常；长上下文模型可能被过早压缩，短上下文模型可能溢出。旧自动化记录升级后不会自动修正协议。

## 建议下一步

1. [AG-1](../docs/migration/tasks/remediation.md#ag-1) 增加 `ModelResolver` 端口与 `ModelResolveRequest`；规格的[运行装配与工具作用域](../docs/migration/modules/agent.md#运行装配与工具作用域)规定自动化、团队、子 Agent 与临时会话共用它。
2. [AG-3](../docs/migration/tasks/remediation.md#ag-3) 让 `crates/agent/src/automation.rs` 的 `run_options` 经 `ModelResolver` 得到协议、连接修订和上下文上限，删除固定的 `openai-completions`、`262144`、`32768`；无法解析时保留记录并以类型化状态报告。
3. `app` 保存自动化时写入已解析的协议；旧记录在加载时由 `app` 补全。
4. 用假 `ModelResolver` 覆盖三种协议、缺失供应商、上下文上限和输出上限。
5. 收口条件：`cargo test -p agent --locked --test automation` 通过，并断言脚本模型收到的 `ModelSelection` 与记录对应的协议和上限一致。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- [修复施工单 AG-1](../docs/migration/tasks/remediation.md#ag-1)
- [修复施工单 AG-3](../docs/migration/tasks/remediation.md#ag-3)
- `master:apps/server/src/agent/runtime/automations.ts`
- `crates/agent/src/automation.rs`
