# Real MCP, A2A and search services have no redacted integration testing

Module: connectors

## Background

Current MCP, A2A and web capabilities are accepted only with local fake services, loopback HTTP and fixed fixtures. Real remote MCP services, A2A teams, DuckDuckGo HTML pages, DeepSeek Search and Tavily have no recordings or manual integration testing; the DeepSeek search endpoint's path, host name and fields are still [external facts to be verified](../docs/architecture/modules/connectors.md#open-questions).

## Current gap

- There are no redacted request/response recordings and replay fixtures for real services.
- There is no verification of DeepSeek/Tavily authentication, quota, 429 and empty-result mapping.
- There is no verification of DuckDuckGo's current HTML structure and challenge-page changes.
- There are no real A2A Card, JSON-RPC/REST stream and remote cancellation samples.

## Impact

When a real service's protocol or page structure changes, the feature may fail outright; the impact is limited to the corresponding external capability. A real service failure does not trigger automatic retries or service switching, so there is no duplicate-payment path.

## Suggested next steps

1. In an authorized isolated environment, record and redact per the steps in [remediation `CN-9`](../docs/migration/tasks/remediation.md#cn-9), and turn the results into replay fixtures under `crates/connectors/tests/fixtures/live/`.
2. Closing condition: `cargo test -p connectors --locked --test mcp_replay --test a2a_replay --test web_replay` passes using the redacted recordings, the manual integration record is attached to the change description, and the DeepSeek open question is updated to verified or reverted.

## Related

- [connectors module specification](../docs/architecture/modules/connectors.md#web-search-and-page-reading)
- [connectors work order](../docs/migration/tasks/connectors.md#t2-implement-mcp-connections-catalogs-and-calls)
- [connectors work order](../docs/migration/tasks/connectors.md#t4-implement-the-a2a-remote-team-client)
- [connectors work order](../docs/migration/tasks/connectors.md#t6-web-search-and-page-reading)
- [remediation CN-9](../docs/migration/tasks/remediation.md#cn-9)
