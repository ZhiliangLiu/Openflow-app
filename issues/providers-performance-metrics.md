# 性能与取消收尾指标

模块：providers

## 来龙去脉

模块验收要求记录每个协议首事件延迟、媒体下载峰值内存和取消收尾耗时，并先在 macOS 验收，再用相同回放验证 Windows 和 Linux 的 TLS、代理和取消。

## 当前缺口

当前测试只验证事件和终态，没有首事件延迟、100 MiB 下载峰值内存和取消到流结束耗时的测量，也没有跨平台数字。

## 影响

无法判断长流、100 MiB 下载和取消路径是否满足性能目标，也没有跨平台证据。

## 建议下一步

1. 按 [PRV-7](../docs/migration/tasks/remediation.md#prv-7) 增加仅测量、不做断言的忽略型测试 `tests/platform_network.rs::measure_*`，输出首事件、峰值内存、取消到流结束的耗时。
2. 三个平台用同一组本地回放运行并把数字记录在本文件。
3. 收口条件：`cargo test -p providers --locked --test platform_network -- --ignored --nocapture measure` 在三个平台上运行成功，输出已记录。

## 相关

- [providers 模块规格](../docs/migration/modules/providers.md)
- [providers 施工单](../docs/migration/tasks/providers.md)
- [修复施工单 PRV-7](../docs/migration/tasks/remediation.md#prv-7)
