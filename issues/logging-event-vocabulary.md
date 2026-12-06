# logging 的消息与字段白名单写死在代码里，业务 crate 的事件几乎全被丢弃

模块：logging

## 来龙去脉

`logging` 对每条事件只放行固定集合：`crates/logging/src/redact.rs` 的 `safe_message` 只有 9 条英文短语，`safe_number_field` 只有 11 个数值字段，`text_field_name` 只有 `task_id`、`session_id`、`project_id`、`state`、`status` 与三个 `error.*` 字段。集合之外的消息变成 `log event`，字段被丢弃（`crates/logging/src/layer.rs` 的 `FieldVisitor`）。这样做是为了让脱敏不依赖调用方自觉。

模块规格现在把词表写入契约：每个 crate 发布 `LOG_EVENTS`，`app` 经 `LogConfig::with_events` 注入，并新增 `agent_run_id` 字段，见 [事件词表](../docs/migration/modules/logging.md#事件词表)。旧版没有结构化日志（`master:apps/desktop/src/bootstrap.ts` 只包装 `console`），没有可沿用的字段名。

## 当前缺口

- `LogEvents`、`LogConfig::with_events`、`LogError::InvalidEvents` 不存在，词表无法扩展。
- 业务 crate 当前发出的消息不在 9 条短语内：`crates/connectors`（87 处）、`crates/workspace`（21 处）、`crates/providers`（18 处）、`crates/canvas`（17 处）、`crates/agent`（16 处）、`crates/app`（9 处）的 `logging::<level>!` 调用，消息如 `application started`、`a2a card fetched`、`agent run started` 全部被记为 `log event`。
- 这些调用携带的 `provider`、`phase`、`binding`、`operation`、`models`、`provider_id` 等字段不在名单内，被丢弃。
- `crates/agent/src/runtime.rs` 用 `run_id = %run_id` 记录 agent 运行，`run_id` 不在名单内，被丢弃；`agent_run_id` 字段不存在。
- 写线程的汇总记录用自由文本 `log delivery losses`（`crates/logging/src/writer.rs`），不是事件名。

## 影响

日志面板和诊断包里的业务事件只剩级别、目标和固定占位消息，无法按事件检索，也无法按 agent 运行定位问题。不会泄露内容，但日志对排障几乎没有价值。

## 建议下一步

1. 在 `logging` 增加 `LogEvents`、`LogConfig::with_events`、`InvalidEvents`，在 `redact.rs` 与 `layer.rs` 按词表放行消息与数值字段，增加 `agent_run_id` 文本字段，并把汇总记录改为内置事件 `logging.delivery_losses`（见 LOG-1、LOG-2、LOG-4）。
2. 各业务 crate 发布 `LOG_EVENTS`，把调用点的消息改为事件名；各 crate 的改动由 [LOG-9](../docs/migration/tasks/remediation.md#log-9) 承担，`app` 在其中注入全部词表。
3. 收口条件：`cargo test -p logging --locked` 通过词表放行、拒绝与 `agent_run_id` 形状的测试；对 `app` 的集成测试里启动、保存事件，用 `LogHandle::query` 取回登记的事件名与数值字段。

## 相关

- [logging 模块规格 › 事件词表](../docs/migration/modules/logging.md#事件词表)
- [logging 施工单](../docs/migration/tasks/logging.md)
- 修复任务：[LOG-1](../docs/migration/tasks/remediation.md#log-1)、[LOG-2](../docs/migration/tasks/remediation.md#log-2)、[LOG-4](../docs/migration/tasks/remediation.md#log-4)
- [脱敏实现](../crates/logging/src/redact.rs)、[采集层](../crates/logging/src/layer.rs)
- [agent 日志脱敏缺口](agent-logging-redaction.md)
