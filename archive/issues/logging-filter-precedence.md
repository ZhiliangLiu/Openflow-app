# logging 的 OPENFLOW_LOG 只在初始化时生效，且非法值使初始化失败

模块：logging

## 来龙去脉

模块规格规定过滤规则优先级为合法的 `OPENFLOW_LOG`、`LogConfig::with_filter`、默认值，环境变量生效期间 `set_filter` 返回 `FilterPinned`，非法环境变量被忽略并报告，见 [过滤规则优先级](../../docs/migration/modules/logging.md#filter-rule-precedence)。旧版没有过滤设置。

## 当前缺口

- `crates/logging/src/handle.rs` 的 `init` 读取 `OPENFLOW_LOG` 后用 `filter(&directives)?` 解析，环境变量不合法时 `init` 返回 `InvalidFilter`，日志整体不可用。
- `set_filter` 无条件重载过滤器，环境变量设置的规则会被界面设置覆盖。
- 没有 `LogError::FilterPinned`、`FilterSource` 与 `LogStatus::filter_source()`。

## 影响

环境变量拼写错误会让应用在没有日志的状态下运行；开发者用环境变量固定的规则会被界面静默改掉，排查结果不可复现。

## 建议下一步

1. LOG-1 增加 `FilterPinned`、`FilterSource`、`LogStatus::filter_source`。
2. LOG-3 修改 `init` 与 `set_filter`，并在 `status()` 暴露来源。
3. 收口条件：`cargo test -p logging --locked --test logging` 的子进程测试覆盖合法环境变量优先、非法环境变量被忽略且 `init` 成功、`set_filter` 返回 `FilterPinned` 且旧规则不变、未设置环境变量时 `set_filter` 生效。

## 相关

- [logging 模块规格 › 过滤规则优先级](../../docs/migration/modules/logging.md#filter-rule-precedence)
- [logging 施工单](../../docs/migration/tasks/logging.md)
- 修复任务：[LOG-1](../../docs/migration/tasks/remediation.md#log-1)、[LOG-3](../../docs/migration/tasks/remediation.md#log-3)
- [初始化实现](../../crates/logging/src/handle.rs)
