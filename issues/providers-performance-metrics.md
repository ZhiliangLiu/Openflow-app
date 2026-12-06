# 性能与取消收尾指标

模块：providers

## 来龙去脉

模块验收要求记录每个协议首事件延迟、媒体下载峰值内存和取消收尾耗时，并先在 macOS 验收，再用相同回放验证 Windows 和 Linux 的 TLS、代理和取消。当前测试只验证事件和终态，没有性能测量。

## 影响

无法判断长流、100 MiB 下载和取消路径是否满足性能目标，也没有跨平台证据。

## 建议下一步

加一个仅测量、不做断言的基准/报告测试或手动脚本；记录首事件、峰值内存、取消到流结束的耗时。三平台使用同一组回放，代理和 TLS 使用本地测试证书/代理。

## 相关

- [providers 模块规格](../docs/migration/modules/providers.md)
- [providers 施工单](../docs/migration/tasks/providers.md)
