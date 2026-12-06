# 网页抓取的 TLS 对端校验没有端到端夹具

模块：connectors

## 来龙去脉

`crates/connectors/src/web.rs` 用 `reqwest` 的 `connector_layer` 包装 `Connected` 的 `HttpInfo`，在连接后核对实际对端地址，并用自定义 `Resolve` 固定已验证的 DNS 结果。现有测试使用回环明文 HTTP；TLS 连接上 `HttpInfo` 的传播、证书校验和代理隔离没有端到端样本。

## 当前缺口

- 没有受控 TLS 服务器和本地 CA/证书夹具。
- 没有在 TLS 连接上验证允许/拒绝对端地址。
- 没有在三平台验证 TLS 根、`direct` 模式的代理隔离、`system_proxy` 模式和取消收尾。

## 影响

TLS 下的对端校验可能失效或被绕过，网页抓取的 SSRF 边界没有完整证据；影响限于网页抓取功能。

## 建议下一步

1. 按 [remediation `CN-10`](../docs/migration/tasks/remediation.md#cn-10) 增加 `crates/connectors/tests/web_tls.rs` 与提交的 PEM 夹具，覆盖 `direct` 与 `system_proxy` 两种模式。
2. 收口条件：`cargo test -p connectors --locked --test web_tls` 在 macOS、Windows、Linux 通过，覆盖允许对端、错误对端、证书失败和代理路径。

## 相关

- [connectors 模块规格](../docs/migration/modules/connectors.md#联网搜索与网页读取)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t6-联网搜索与网页读取)
- [remediation CN-10](../docs/migration/tasks/remediation.md#cn-10)
- `crates/connectors/src/web.rs`
