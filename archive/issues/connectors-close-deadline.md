# McpClient::close closes connections serially and is not bounded by a deadline

Module: connectors

## Background

The specification requires `McpClient::close` to close all connections concurrently, with an overall deadline equal to the earlier of the context deadline and 5 seconds, and to force-kill the process tree after the timeout. Today `close` in `crates/connectors/src/mcp.rs` runs `await shutdown` for each connection sequentially, the `_context` parameter is unused, and each connection has its own `CLEANUP_TIMEOUT`.

## Current gap

- Close time grows linearly with the number of connections, with no bound on the total.
- `close` and `disconnect` ignore the context deadline.
- There is no path or test for force-killing the process tree after a timeout.

## Impact

When the app exits or switches projects, multiple poorly behaved MCP servers can delay shutdown for a long time, blocking the exit flow.

## Suggested next steps

1. Per [remediation `CN-6`](../../docs/migration/tasks/remediation.md#cn-6), close concurrently and apply the deadline.
2. Closing condition: `cargo test -p connectors --locked --test integration mcp::close_runs_connections_concurrently_within_deadline` passes.

## Related

- [connectors module specification](../../docs/architecture/modules/connectors.md#mcp-client)
- [connectors work order](../../docs/migration/tasks/connectors.md#t2-implement-mcp-connections-catalogs-and-calls)
- [remediation CN-6](../../docs/migration/tasks/remediation.md#cn-6)
- `crates/connectors/src/mcp.rs`
