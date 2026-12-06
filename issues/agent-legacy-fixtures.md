# 旧会话与自动化夹具仍是合成样本

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/agent/runtime/sessions.ts` 管理 v1–v3 会话；模块规格要求用锁定的 Pi 0.85.1、`bun.lock` 校验和与 Openflow 补丁，在临时工作区离线录制分支、压缩、自定义条目、子 Agent 和目标轮次，脱敏后存入 `crates/agent/tests/fixtures/`。当前仓库没有这些真实样本，`tests/fixtures/session-v1.jsonl`、`session-v2.jsonl`、`session-v3.jsonl` 和 `agent-automations.json` 都是按文档构造的合成数据。

## 当前缺口

- 没有真实旧版会话的叶恢复、分支、压缩、`openflow*` 自定义记录和子 Agent 样本。
- 没有真实旧版 `agentAutomations.json` 的未知字段、运行状态和历史错误格式。
- Rust 压缩切点、CJK 估算和实际模型用量尚未与旧版逐点比较。
- 夹具 README 已说明合成来源，但发布前仍需替换。

## 影响

测试可以证明格式自洽，不能证明旧版文件在 Rust 实现中打开、续写和重开后保持兼容。压缩切点和估算误差可能导致旧会话上下文被错误裁剪。

## 建议下一步

1. 按 [AG-10](../docs/migration/tasks/remediation.md#ag-10) 使用锁定版本的旧版运行时在临时工作区录制 v1/v2/v3、分支、压缩、自定义条目、子 Agent、目标轮次和自动化文件。
2. 按 `crates/agent/tests/fixtures/README.md` 的脱敏规则去除凭据、路径和个人内容，保留记录顺序与未知字段，并在 README 记录样本来源与校验和。
3. 用同一批样本比较 Rust 与旧版的叶、投影、压缩摘要和 CJK 估算，记录差异并修正实现或明确偏差。
4. 收口条件：`cargo test -p agent --locked --test legacy` 通过，且对照记录包含样本来源、校验和和压缩切点结果。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- [修复施工单 AG-10](../docs/migration/tasks/remediation.md#ag-10)
- `crates/agent/tests/fixtures/README.md`
- `crates/agent/src/session.rs`
