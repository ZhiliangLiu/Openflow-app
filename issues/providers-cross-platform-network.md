# Windows 与 Linux 的 TLS、代理和取消验证

模块：providers

## 来龙去脉

当前只在 macOS 上运行本地 `wiremock` 和单元/集成测试。`reqwest` 使用 rustls，代理从环境读取，取消覆盖文本流、轮询和下载，但三平台的证书、代理和取消收尾没有实测。

## 影响

Windows/Linux 上的企业代理、证书链和连接关闭行为可能与 macOS 不同，尤其是长时间 SSE 和 100 MiB 下载取消。

## 建议下一步

在 Windows 和 Linux 上用同一组脱敏回放和本地代理跑取消/超时场景，记录 TLS、代理环境变量、连接关闭和取消收尾结果；差异进入本文件，不在 CI 中访问真实供应商。

## 相关

- [providers 模块规格](../docs/migration/modules/providers.md)
- [providers 施工单](../docs/migration/tasks/providers.md)
