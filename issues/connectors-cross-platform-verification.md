# MCP and browser child processes are verified only on macOS

Module: connectors

## Background

T2's stdio tests and T5's real browser tests currently run only on macOS. The code uses `process-wrap` process groups on Unix and `JobObject` on Windows, and discovers browser executables in a per-platform candidate order; these platform branches have no run records.

## Current gap

- There are no Windows/Linux results for MCP stdio child process tree cleanup, cancellation and stderr limits.
- There are no Windows/Linux results for browser discovery, launch, context isolation, shutdown and leftover processes.
- There are no records of paths, permissions, byte streams and frame sizes on the three platforms.

## Impact

There is no evidence about platform-specific child process leaks, launch failures or path errors; the impact is limited to MCP and browser features and does not affect local editing.

## Suggested next steps

1. Share [remediation `CN-8`](../docs/migration/tasks/remediation.md#cn-8) with [`connectors-mcp-stdio-test-server`](../archive/issues/connectors-mcp-stdio-test-server.md): first complete the portable test binary, then run it on all three platforms.
2. Closing condition: `cargo test -p connectors --locked --test integration mcp::` and `cargo test -p connectors --locked --test integration browser:: -- --ignored` pass on macOS, Windows and Linux respectively, and the result table (OS version, browser version, leftover process count of 0) is attached to the change description; failing items are fixed and rerun, leaving no unregistered differences.

## Related

- [connectors module specification](../docs/architecture/modules/connectors.md#acceptance-and-testing)
- [connectors work order](../docs/migration/tasks/connectors.md#t2-implement-mcp-connections-catalogs-and-calls)
- [connectors work order](../docs/migration/tasks/connectors.md#t5-browser-tools-and-live-view)
- [remediation CN-8](../docs/migration/tasks/remediation.md#cn-8)
- `crates/connectors/src/mcp.rs`
- `crates/connectors/src/browser.rs`
