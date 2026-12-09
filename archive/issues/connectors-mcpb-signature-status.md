# MCPB 预览不报告包签名状态

模块：connectors

## 来龙去脉

模块规格要求包签名未验证时显示其状态。官方 MCPB 的签名块追加在 ZIP 尾部：`MCPB_SIG_V1`、4 字节小端长度、DER 编码的 PKCS#7、`MCPB_SIG_END`，官方工具同时把块长度加进 ZIP 结束记录的注释长度。规格规定先识别签名块再解析 ZIP，状态为 `Unsigned`、`PresentUnverified { block_sha256 }`、`Malformed`，不做密码学校验。当前 `crates/connectors/src/mcp_bundle.rs` 的 `inspect` 只解析清单和归档摘要，`McpBundlePreview`、`McpBundleInstallPlan` 和 `McpBundleRecord` 没有签名状态。

## 当前缺口

- 没有 `McpBundleSignatureStatus` 与尾块识别。
- 预览、安装计划和记录不能告诉宿主“未签名”“签名未验证”或“签名块损坏”。
- 没有无签名、未验证、块损坏、EOCD 已调整与未调整的签名夹具。

## 影响

界面无法展示签名状态；当前实现不会把签名当作信任依据，因此没有安全回退，但规格要求的可观察状态缺失。

## 建议下一步

1. 按[MCPB 本地服务器包](../../docs/migration/modules/connectors.md#mcpb-local-server-bundles)实现，由 [remediation `CN-3`](../../docs/migration/tasks/remediation.md#cn-3) 施工；ZIP 必须在含签名块的原始字节上解析。
2. 收口条件：`cargo test -p connectors --locked --test mcp_bundle mcpb_signature_block_is_reported_without_trust` 覆盖四种夹具并通过。

## 相关

- [connectors 模块规格](../../docs/migration/modules/connectors.md#mcpb-local-server-bundles)
- [connectors 施工单](../../docs/migration/tasks/connectors.md#t3-implement-mcpb-package-preflight-configuration-and-publication-handoff)
- [remediation CN-3](../../docs/migration/tasks/remediation.md#cn-3)
- `crates/connectors/src/mcp_bundle.rs`
