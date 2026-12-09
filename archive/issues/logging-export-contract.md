# logging 诊断导出写入调用方指定目录，缺少上界、记录上限和取消

模块：logging

## 来龙去脉

[迁移规范](../../docs/migration/AGENTS.md#hard-constraints)规定 `logging` 只在给定的日志目录中写入日志文件和诊断包。模块规格把导出固定到 `<日志目录>/exports/`，范围为 `from`、`to`、`run`，带记录上限和取消回调，由 `app` 与 `ui` 在文件管理器中显示结果，见 [诊断导出](../../docs/migration/modules/logging.md#diagnostics-export)。旧版没有诊断导出。

## 当前缺口

- `LogHandle::export_diagnostics(range, destination: &Path)`（`crates/logging/src/handle.rs`）把 `openflow-diagnostics-<id>` 建在调用方给出的任意目录下，`crates/logging/src/diagnostics.rs` 的 `Export::new` 只要求该目录存在。
- `ExportRange` 是 `Since(SystemTime)` 与 `Run(String)` 两个变体的枚举，没有上界 `to`，也不能组合。
- 没有记录上限：`write_bundle` 按 256 行分页一直写到快照上界。
- 没有取消入口，也没有 `LogError::ExportCancelled`。
- `DiagnosticsReport` 没有 `truncated()`。
- 空范围没有被拒绝。

## 影响

调用方可以让日志模块写入日志目录之外的位置，违反数据写入边界；对接近 500 MB 的日志库，导出无法取消，输出大小无上限。

## 建议下一步

1. LOG-1 引入 `ExportRange` 构建器、`DiagnosticsReport::truncated`、`LogError::ExportCancelled`、新的 `export_diagnostics` 签名。
2. LOG-5 在 `diagnostics.rs` 实现 `exports/` 目录、范围交集、保留最新 `max_records` 条、批间取消与清理。
3. LOG-3 在 `handle.rs` 接线，并更新 `crates/logging/tests/logging.rs`。
4. 收口条件：`cargo test -p logging --locked` 通过导出位置、空范围、同名冲突、上限截断和取消清理的测试；`export_diagnostics` 不再接受目的地参数。

## 相关

- [logging 模块规格 › 诊断导出](../../docs/migration/modules/logging.md#diagnostics-export)
- [logging 施工单](../../docs/migration/tasks/logging.md)
- 修复任务：[LOG-1](../../docs/migration/tasks/remediation.md#log-1)、[LOG-3](../../docs/migration/tasks/remediation.md#log-3)、[LOG-5](../../docs/migration/tasks/remediation.md#log-5)
- [诊断导出实现](../../crates/logging/src/diagnostics.rs)
- [诊断导出耗时与内存未验证](../../issues/logging-diagnostics-export.md)
