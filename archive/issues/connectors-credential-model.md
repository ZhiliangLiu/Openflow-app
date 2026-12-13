# MCP credentials have three paths into connections, inconsistent with the unified Secret model

Module: connectors

## Background

The specification requires all outbound credentials to be passed in memory only as `Secret`, and MCP request header values only through `McpConnectConfig::with_secret_header`. Today `McpTransport::StreamableHttp.headers` in `crates/connectors/src/mcp.rs` is a plaintext `BTreeMap<String, String>` read directly by `http_transport_config`; there is also `McpConnectConfig::with_bearer_token`.

## Current gap

- `with_secret_header` does not exist, and `with_bearer_token` coexists with plaintext `headers`.
- `McpConnectConfig::new` keeps the header values inside the transport, so the connection path can read values not wrapped in `Secret`.
- There is no test asserting that `Debug`, projections and logs contain no header values.

## Impact

Credentials may leak through `Debug`, error chains or logs; callers cannot know which path is authoritative. The impact is limited to MCP Streamable HTTP servers.

## Suggested next steps

1. Rework per the [credential model](../../docs/architecture/modules/connectors.md#credential-model), implemented by [remediation `CN-2`](../../docs/migration/tasks/remediation.md#cn-2), and remove `with_bearer_token`.
2. Closing condition: `cargo test -p connectors --locked --test integration mcp::diagnostics_do_not_expose_credentials` passes, and `McpConnectConfig`'s `Debug` output contains no header values.

## Related

- [connectors module specification](../../docs/architecture/modules/connectors.md#credential-model)
- [connectors work order](../../docs/migration/tasks/connectors.md#t2-implement-mcp-connections-catalogs-and-calls)
- [remediation CN-2](../../docs/migration/tasks/remediation.md#cn-2)
- `crates/connectors/src/mcp.rs`
