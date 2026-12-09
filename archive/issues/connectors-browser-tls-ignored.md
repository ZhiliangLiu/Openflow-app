# 浏览器默认忽略 HTTPS 证书错误

模块：connectors

## 来龙去脉

`chromiumoxide 0.9.1` 的 `HandlerConfig::default()` 设置 `ignore_https_errors: true`，`Browser::connect` 使用该默认值，目标的 `NetworkManager` 随之发送 `Security.setIgnoreCertificateErrors(true)`。`HandlerConfig` 与 `Browser::connect_with_config` 是公开的。规格要求浏览器验证 HTTPS 证书。`crates/connectors/src/browser.rs` 的启动路径调用 `Browser::connect(&websocket)`。

## 当前缺口

- 浏览器对所有证书错误（过期、主机名不符、自签名）静默放行。
- 没有用自签名证书站点验证导航被拒绝的测试。

## 影响

Agent 或用户通过浏览器访问的 HTTPS 站点遭中间人攻击时不会有任何提示，会话中输入的凭据可被窃取；这是安全缺陷。影响限于浏览器功能。

## 建议下一步

1. 按 [remediation `CN-1`](../../docs/migration/tasks/remediation.md#cn-1) 改用 `Browser::connect_with_config` 并设 `ignore_https_errors: false`，证书错误映射为 `connectors.browser_navigation_failed`。
2. 收口条件：`cargo test -p connectors --locked --test browser tls_errors_fail_navigation` 通过；`cargo test -p connectors --locked --test browser -- --ignored` 在 macOS 通过。

## 相关

- [connectors 模块规格](../../docs/migration/modules/connectors.md#browser-and-live-view)
- [connectors 施工单](../../docs/migration/tasks/connectors.md#t5-browser-tools-and-live-view)
- [remediation CN-1](../../docs/migration/tasks/remediation.md#cn-1)
- `crates/connectors/src/browser.rs`
