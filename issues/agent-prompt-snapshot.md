# 系统提示词没有快照验收

模块：agent

## 来龙去脉

`master:apps/server/src/agent/runtime/prompt.ts` 的 `buildSystemPrompt` 与默认提示词；`crates/agent/src/runtime.rs` 的 `build_system_prompt` 复制旧版默认提示词，支持单层条件块、技能目录、工具摘要、guideline、环境 JSON 和 50000 字符上限。模块规格要求提示词条件块与插值的快照。

当前测试只覆盖运行行为，没有固定提示词输出；默认模板、技能条件、工具分组、平台/时区插值和截断只能人工检查。

## 当前缺口

- 没有 `insta` 快照固定默认提示词、条件块、技能/工具/guideline 插值和长度上限。
- 没有覆盖自定义系统提示词、空工具列表、`skillOperator` 分支和 `resources.instructions` 追加顺序。
- 没有覆盖超过 50000 字符时的截断边界。

## 影响

提示词内容漂移或模板条件错误不会被 CI 发现，可能改变模型行为或超过上限。

## 建议下一步

1. 按 [AG-11](../docs/migration/tasks/remediation.md#ag-11) 在 `crates/agent/tests/prompt.rs` 调用 `build_system_prompt`（拆分后在 `crates/agent/src/context.rs`），用 `insta` 快照固定默认、无工具、有技能、计划模式、定时任务和宿主环境优先级的输出。
2. 覆盖 50000 字符上限、空自定义提示词和资源追加顺序。
3. 收口条件：`cargo test -p agent --locked --test prompt` 通过，新增快照经人工审阅。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- [修复施工单 AG-11](../docs/migration/tasks/remediation.md#ag-11)
- `crates/agent/src/runtime.rs`
