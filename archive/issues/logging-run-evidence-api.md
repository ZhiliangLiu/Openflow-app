# logging 的运行证据没有完整的公共接口：panic 标记不可读、图形后端无法写入

模块：logging

## 来龙去脉

`runs` 表保存 `panic_observed_at` 与 `gpu_backend`，诊断包导出它们。模块规格规定 `PreviousRun::panic_observed()` 与 `LogHandle::set_gpu_backend(GpuBackend)`，见 [契约](../../docs/migration/modules/logging.md#public-interface)。一次运行可能先捕获 panic、后来正常关闭，两条证据同时存在。

## 当前缺口

- `PreviousRun::exit()`（`crates/logging/src/contracts.rs`）在 `ended_at` 存在时直接返回 `Clean`，`panic_observed_at` 不可读，panic 后正常关闭的运行丢失 panic 提示。
- `gpu_backend` 在 `crates/logging/src/handle.rs` 的 `new_run` 中固定为 `None`，没有任何写入路径；`diagnostics.rs` 只放行 `metal`、`vulkan`、`dx12`，但没有对应枚举。
- 没有 `GpuBackend` 类型与写线程更新命令。

## 影响

`ui` 无法提示“上次运行记录到应用异常”这一场景；诊断包的图形后端字段永远为空，图形问题无法按后端归类。

## 建议下一步

1. LOG-1 增加 `PreviousRun::panic_observed`、`GpuBackend`、`set_gpu_backend` 签名。
2. LOG-4 在 `writer.rs`、`database.rs` 增加更新 `runs.gpu_backend` 的写线程命令；LOG-3 在 `handle.rs` 接线。
3. 收口条件：`cargo test -p logging --locked` 覆盖 panic 后正常关闭时 `panic_observed()` 为真而 `exit()` 为 `Clean`，以及 `set_gpu_backend` 后诊断包 `runs.json` 含该值。

## 相关

- [logging 模块规格 › 契约](../../docs/migration/modules/logging.md#public-interface)
- [logging 施工单](../../docs/migration/tasks/logging.md)
- 修复任务：[LOG-1](../../docs/migration/tasks/remediation.md#log-1)、[LOG-3](../../docs/migration/tasks/remediation.md#log-3)、[LOG-4](../../docs/migration/tasks/remediation.md#log-4)
- [运行证据实现](../../crates/logging/src/contracts.rs)
