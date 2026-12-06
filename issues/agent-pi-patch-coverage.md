# Pi 补丁行为没有逐条回归用例

模块：agent

## 来龙去脉

模块规格要求复现 `patches/piAgentCore.patch` 和 `patches/piCodingAgent.patch` 的队列身份、取消、重试、压缩和 CJK 估算行为。当前实现自行实现运行循环，测试覆盖了基础队列、取消、工具调用和会话迁移，但没有按补丁逐条对照。

## 当前缺口

- 没有验证同文异 ID 的消息互不影响、出队后不可编辑、取消保留已取出的自定义消息。
- 没有验证重试替换失败片段、压缩后继续运行、取消结束压缩和保留应归档自定义消息。
- 没有用旧版补丁夹具对照 CJK 区段按四个估算字符计入除以四的行为。
- 没有覆盖队列提升、`followUp` 一次消费和取消后队列取回的组合。

## 影响

旧版补丁修正的边界行为可能在 Rust 实现中回归，表现为消息编辑错对象、取消后重复消费、重试重复计费或压缩切点偏移。

## 建议下一步

1. 按 [AG-11](../docs/migration/tasks/remediation.md#ag-11) 从两个补丁提取行为清单，在 `crates/agent/tests/patches.rs` 增加对应脚本模型/假工具用例，测试名带补丁条目标识。
2. 用固定文本样本比较 CJK 与普通字符的估算结果，记录与旧版压缩切点的差异。
3. 覆盖取消、重试、压缩三者的交叉顺序，保留已提交工具结果和队列修订。
4. 收口条件：`cargo test -p agent --locked --test patches` 通过，且每条补丁行为在测试名中可对照。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- [修复施工单 AG-11](../docs/migration/tasks/remediation.md#ag-11)
- `patches/piAgentCore.patch`
- `patches/piCodingAgent.patch`
- `crates/agent/tests/runtime.rs`
