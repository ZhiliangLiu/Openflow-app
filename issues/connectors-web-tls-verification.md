# 网页抓取的 TLS 对端校验没有端到端夹具

模块：connectors

## 来龙去脉

`crates/connectors/src/web.rs` 用 `reqwest` 的 `connector_layer` 包装 `hyper_util::client::legacy::connect::Connected` 的 `HttpInfo`，在连接后核对实际对端地址，并用自定义 `Resolve` 固定已验证的 DNS 结果。现有测试使用回环明文 HTTP；TLS 连接上 `HttpInfo` 的传播、证书校验和代理隔离没有端到端样本。HTTPS 到 HTTP 的降级只在重定向校验中测试。

## 当前缺口

- 没有受控 TLS 服务器和本地 CA/证书夹具。
- 没有在 TLS 连接上验证允许/拒绝对端地址。
- 没有在三平台验证 TLS 根、代理环境和取消收尾。

## 影响

TLS 下的对端校验可能失效或被绕过，网页抓取的 SSRF 边界没有完整证据；影响限于网页抓取功能。

## 建议下一步

1. 增加本地 TLS 夹具（自签 CA、服务器证书和客户端信任配置），在 `crates/connectors/src/web.rs` 的测试传输上验证 `HttpInfo` 和 peer guard。
2. 覆盖允许对端、错误对端、证书失败和代理不走抓取客户端。
3. 在 macOS、Windows、Linux 记录 TLS 根和取消行为。
4. 收口条件：`cargo test -p connectors --locked --lib web` 覆盖 TLS 对端允许和拒绝，三平台记录完成。

## 相关

- [connectors 模块规格](../docs/migration/modules/connectors.md#联网搜索与网页读取)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t6-联网搜索与网页读取)
- `crates/connectors/src/web.rs`
