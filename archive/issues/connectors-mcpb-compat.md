# MCPB accepts only manifests 0.3 and 0.4, and has no runtime probe

Module: connectors

## Background

master's `readDxt` accepts `manifest_version` or `dxt_version` 0.1, 0.2 and 0.3; official MCPB manifests have four versions, 0.1 through 0.4. The specification requires accepting 0.1 through 0.4, and requires the runtime version to be probed by `app` through `McpBundleRuntime::probe` after the user approves the path, with `inspect` and `plan_install` starting no process. Today `manifest_format_version` in `crates/connectors/src/mcp_bundle.rs` accepts only 0.3 and 0.4, the runtime can only be supplied by the host in `McpBundleEnvironment`, and there is no probe function.

## Current gap

- Packages with manifests 0.1 and 0.2 are rejected, so legacy packages users already have cannot be installed.
- There is no `McpBundleRuntime::probe`, so the host cannot obtain the version without violating "preflight starts no process".
- There are no fixtures for 0.1 through 0.4 and `dxt_version`.

## Impact

MCP packages that legacy users installed with 0.1 or 0.2 manifests cannot be reinstalled in the new version; the runtime status of Node/Python packages can only be solved by the host itself.

## Suggested next steps

1. Implement per [remediation `CN-3`](../../docs/migration/tasks/remediation.md#cn-3), together with signature status.
2. Closing condition: `cargo test -p connectors --locked --test integration mcp_bundle::static_mcpb_manifests_preview_without_execution` covers all four versions, and the fake-executable test for `McpBundleRuntime::probe` passes.

## Related

- [connectors module specification](../../docs/architecture/modules/connectors.md#mcpb-local-server-bundles)
- [connectors work order](../../docs/migration/tasks/connectors.md#t3-implement-mcpb-package-preflight-configuration-and-publication-handoff)
- [remediation CN-3](../../docs/migration/tasks/remediation.md#cn-3)
- `crates/connectors/src/mcp_bundle.rs`
