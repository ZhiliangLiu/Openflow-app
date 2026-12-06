# 日志字段没有内容泄露回归测试

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/agent/runtime/index.ts` 的运行日志只记录任务与工具状态；当前运行日志使用 `logging::info!`/`warn!`/`error!` 记录会话 ID、运行 ID、耗时和稳定码。模块规格要求提示词、回复内容、附件正文和工具参数不进入 `info` 及以上。

当前没有捕获日志 sink 的测试；只能人工检查 `execute_run`、`model_turn`、`execute_tools` 和自动化路径的日志字段。

## 当前缺口

- 没有断言 `info`/`warn`/`error` 不含提示词、回复、附件正文和工具参数。
- 没有覆盖工具错误、模型错误、重试、压缩和自动化认领的日志字段。
- 没有验证错误码链和 `error.id` 的关联字段。

## 影响

后续改动可能把用户内容或密钥写入日志，造成隐私泄露；缺少结构化字段也会降低故障定位能力。

## 建议下一步

1. 按 [AG-13](../docs/migration/tasks/remediation.md#ag-13) 在 `crates/agent/tests/logging.rs` 用 `tracing` 捕获器记录运行日志，覆盖正常、工具失败、模型失败、重试、压缩、取消和自动化认领路径。
2. 断言 `info` 及以上只含 ID、计数、字节数、耗时和稳定码，`debug` 不含外部消息原文。
3. 收口条件：`cargo test -p agent --locked --test logging` 通过。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- [修复施工单 AG-13](../docs/migration/tasks/remediation.md#ag-13)
- `crates/agent/src/runtime.rs`
