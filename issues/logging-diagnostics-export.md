# 诊断导出接近容量阈值时的耗时、内存和取消未验证

模块：logging

## 来龙去脉

诊断导出按批读取日志和数据库状态，输出为目录，不压缩。模块规格已决定导出位置、记录上限（默认 100,000，最大 1,000,000）、批间取消和无进度流，见 [诊断导出](../docs/migration/modules/logging.md#诊断导出)；代码与该设计的差距记在 [logging-export-contract](../archive/issues/logging-export-contract.md)。上限默认值是否合适取决于实测。

## 当前缺口

接近容量阈值（约 500 MB）的日志库没有测过导出的耗时和峰值内存，也没有测过记录上限与取消在该规模下的行为。

## 影响

大日志导出可能占用过多内存或耗时过长；没有数据就无法确认记录上限默认值和取消响应时间。

## 建议下一步

1. 按 LOG-6 的命令构造约 500 MB 的日志库，测默认上限与最大上限下导出的耗时、峰值内存和输出大小。
2. 测导出中途取消的响应时间，以及磁盘满和中断后原日志库不变。
3. 结果不满足 LOG-6 的目标时调整记录上限默认值，并同步模块规格。
4. 收口条件：LOG-6 的命令在 macOS 与 Linux 上通过，实测数据写入模块规格验收的性能行。

## 相关

- [logging 模块规格](../docs/migration/modules/logging.md#待定问题)
- [logging 施工单](../docs/migration/tasks/logging.md)
- 修复任务：[LOG-6](../docs/migration/tasks/remediation.md#log-6)
- [诊断导出实现](../crates/logging/src/diagnostics.rs)
