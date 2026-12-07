# 旧自动化夹具仍是合成样本

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/agent/runtime/automations.ts` 读写 `agentAutomations.json`，模块规格要求用真实旧文件验证自动化的往返。当前仓库没有真实样本，`crates/agent/tests/fixtures/agent-automations.json` 是按旧格式合成的。`master` 写入的会话文件不迁移，见 [agent 规格](../docs/migration/modules/agent.md#会话文件)，不在本缺口范围内。

## 当前缺口

- 没有真实旧版 `agentAutomations.json` 的未知字段、运行状态和历史错误格式。
- 夹具 README 已说明合成来源，但发布前仍需替换。

## 影响

测试可以证明格式自洽，不能证明旧版自动化文件在 Rust 实现中打开、续写和重开后保持兼容。

## 建议下一步

1. 在 [agent 施工单](../docs/migration/tasks/agent.md)完成后，在临时工作区用旧版运行时录制自动化文件。
2. 按 `crates/agent/tests/fixtures/README.md` 的脱敏规则去除凭据、路径和个人内容，保留记录顺序与未知字段，并在 README 记录样本来源与校验和。
3. 收口条件：`cargo test -p agent --locked --test legacy` 通过，且对照记录包含样本来源和校验和。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- `crates/agent/tests/fixtures/README.md`
- `crates/agent/src/automation.rs`
