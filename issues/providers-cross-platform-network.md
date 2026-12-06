# Windows 与 Linux 的 TLS、代理和取消验证

模块：providers

## 来龙去脉

当前只在 macOS 上运行本地 `wiremock` 和单元/集成测试。`reqwest` 使用 `rustls-tls`，这个特性只带内置的 webpki 根证书；使用系统信任库（企业根证书）需要 `rustls-tls-native-roots`。代理从环境变量读取，取消覆盖文本流、轮询和下载。

## 当前缺口

没有任何测试在 Windows 或 Linux 上运行；也没有验证环境变量代理、证书链、长时间 SSE 与 100 MiB 下载取消后的连接关闭。是否改用系统信任库尚未决定（见模块规格的待定问题）。

## 影响

Windows/Linux 上的企业代理、自签或企业根证书和连接关闭行为可能与 macOS 不同，尤其是长时间 SSE 和 100 MiB 下载取消；用户会看到连接失败而无法自助排查。

## 建议下一步

1. 按 [修复施工单 PRV-7](../docs/migration/tasks/remediation.md#prv-7) 增加不依赖外网的本地代理与取消场景测试。
2. 在 Windows、Linux、macOS 各运行一次，记录 TLS 根证书来源、代理环境变量、连接关闭和取消收尾结果，差异写入本文件。
3. 收口条件：三个平台上 `cargo test -p providers --locked --test platform_network` 通过，且记录的差异已有处理结论；信任根是否切换由所有者在模块规格中决定。

## 相关

- [providers 模块规格](../docs/migration/modules/providers.md)
- [providers 施工单](../docs/migration/tasks/providers.md)
- [修复施工单 PRV-7](../docs/migration/tasks/remediation.md#prv-7)
