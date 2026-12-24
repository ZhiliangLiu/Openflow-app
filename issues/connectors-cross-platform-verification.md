# MCP and browser child processes and TLS page fetching have no recorded Windows or Linux results

Module: connectors

## Background

T2's stdio tests and T5's real browser tests have no recorded Windows or Linux results. The code uses `process-wrap` process groups on Unix and `JobObject` on Windows, and discovers browser executables in a per-platform candidate order; these platform branches have no run records.

The stdio tests use the test binary itself as the fake server (`stdio_server_mode` in `crates/connectors/tests/integration/mcp.rs`). The tests that check process cleanup, `stdio_uses_approved_argv_and_closes_process_tree` and `close_runs_connections_concurrently_within_deadline`, are compiled only on Unix, and so are the leftover-process checks in `crates/connectors/tests/integration/browser.rs`.

Page fetching is covered over TLS by `mod tls_tests` in `crates/connectors/src/web.rs`, which runs against a loopback server. The tests trust a fixture CA instead of the platform's TLS roots and pass in a proxy address instead of reading the system proxy settings.

## Current gap

- There are no Windows/Linux results for MCP stdio child process tree cleanup, cancellation and stderr limits, and no test exercises the `JobObject` cleanup on Windows.
- There are no Windows/Linux results for browser discovery, launch, context isolation, shutdown and leftover processes.
- The TLS fetch tests (`cargo test -p connectors --lib --locked web::tls_tests`) have no recorded Windows or Linux result, and neither do the platform's TLS roots and system proxy behavior.
- There are no records of paths, permissions, byte streams and frame sizes on the three platforms.

## Impact

There is no evidence about platform-specific child process leaks, launch failures or path errors, or about page fetching failing on certificate or proxy differences; the impact is limited to MCP, browser and web fetching features and does not affect local editing.

## Suggested next steps

1. Per [remediation `CN-8`](../docs/migration/tasks/remediation.md#cn-8), make the process cleanup checks in `mcp.rs` and `browser.rs` under `crates/connectors/tests/integration/` run on Windows as well, then run the commands below on all three platforms.
2. Closing condition: `cargo test -p connectors --locked --test integration mcp::`, `cargo test -p connectors --locked --test integration browser:: -- --ignored` and `cargo test -p connectors --lib --locked web::tls_tests` pass on macOS, Windows and Linux respectively, and the result table (OS version, browser version, leftover process count of 0) is attached to the change description; failing items are fixed and rerun, leaving no unregistered differences.

## Related

- [connectors module specification](../docs/architecture/modules/connectors.md#acceptance-and-testing)
- [connectors work order](../docs/migration/tasks/connectors.md#t2-implement-mcp-connections-catalogs-and-calls)
- [connectors work order](../docs/migration/tasks/connectors.md#t5-browser-tools-and-live-view)
- [remediation CN-8](../docs/migration/tasks/remediation.md#cn-8)
- [remediation CN-10](../docs/migration/tasks/remediation.md#cn-10)
- [MCP stdio test server issue](../archive/issues/connectors-mcp-stdio-test-server.md)
- `crates/connectors/src/mcp.rs`
- `crates/connectors/src/browser.rs`
- `crates/connectors/src/web.rs`
