# MCPB 只接受清单 0.3 与 0.4，且没有运行时探测

模块：connectors

## 来龙去脉

master 的 `readDxt` 接受 `manifest_version` 或 `dxt_version` 为 0.1、0.2、0.3；官方 MCPB 清单有 0.1 至 0.4 四个版本。规格规定接受 0.1 至 0.4，并规定运行时版本由 `app` 在用户批准路径后经 `McpBundleRuntime::probe` 探测，`inspect` 与 `plan_install` 不启动进程。当前 `crates/connectors/src/mcp_bundle.rs` 的 `manifest_format_version` 只接受 0.3 与 0.4，运行时只能由宿主在 `McpBundleEnvironment` 中给出，没有探测函数。

## 当前缺口

- 清单 0.1 与 0.2 的包被拒绝，用户已有的旧包无法安装。
- 没有 `McpBundleRuntime::probe`，宿主无法在不违反“预检无进程启动”的前提下得到版本。
- 没有 0.1 至 0.4 与 `dxt_version` 的夹具。

## 影响

旧版用户用 0.1、0.2 清单安装过的 MCP 包不能在新版重新安装；Node/Python 包的运行时状态只能由宿主自行解决。

## 建议下一步

1. 按 [remediation `CN-3`](../../docs/migration/tasks/remediation.md#cn-3) 实现，与签名状态一并施工。
2. 收口条件：`cargo test -p connectors --locked --test mcp_bundle static_mcpb_manifests_preview_without_execution` 覆盖四个版本，`McpBundleRuntime::probe` 的假可执行文件测试通过。

## 相关

- [connectors 模块规格](../../docs/migration/modules/connectors.md#mcpb-local-server-bundles)
- [connectors 施工单](../../docs/migration/tasks/connectors.md#t3-implement-mcpb-package-preflight-configuration-and-publication-handoff)
- [remediation CN-3](../../docs/migration/tasks/remediation.md#cn-3)
- `crates/connectors/src/mcp_bundle.rs`
