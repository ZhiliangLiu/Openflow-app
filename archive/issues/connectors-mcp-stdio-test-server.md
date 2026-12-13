# MCP stdio integration tests use a Unix shell fake server

Module: connectors

## Background

The work order requires stdio tests to use a subprocess mode of the test binary, covering argv, the minimal environment, the working directory, the stderr limit and process tree cleanup. Today `crates/connectors/tests/mcp.rs` uses a POSIX shell fake server on Unix, and the Windows `JobObject` path is never exercised.

## Current gap

- There is no portable test binary mode, and no Windows stdio lifecycle test.
- Special-character argv, an explicit environment and an invalid working directory are not verified against a real test binary.
- Process tree cleanup after cancellation and normal exit is not verified on Windows.

## Impact

stdio tests differ from how real MCP subprocesses are started, and there is no evidence of Windows behavior; the impact is limited to the MCP stdio feature.

## Suggested next steps

1. Share [remediation `CN-8`](../../docs/migration/tasks/remediation.md#cn-8) with [`connectors-cross-platform-verification`](../../issues/connectors-cross-platform-verification.md): add `stdio_server_mode` and replace the shell fake server.
2. Closing condition: `cargo test -p connectors --locked --test integration mcp::` passes on all three platforms, and `crates/connectors/tests/mcp.rs` no longer references `/bin/sh`.

## Related

- [connectors module specification](../../docs/architecture/modules/connectors.md#mcp-client)
- [connectors work order](../../docs/migration/tasks/connectors.md#t2-implement-mcp-connections-catalogs-and-calls)
- [remediation CN-8](../../docs/migration/tasks/remediation.md#cn-8)
- `crates/connectors/tests/mcp.rs`
- `crates/connectors/src/mcp.rs`
