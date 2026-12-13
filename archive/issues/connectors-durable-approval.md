# Connector authorization is not persisted by configuration digest

Module: connectors

## Background

The specification requires authorization for process startup and non-loopback plaintext HTTP to be stored in `connectors.grants`, keyed by `SHA-256(normalized transport configuration ‖ bundle tree digest)`, and automatically invalidated when the configuration changes; connectors provide `McpServerRecord::approval_digest`, and grant records and approval requests are defined by `app`. Today `connectors` has no digest function, and authorization is expressed only by `with_executable` and `with_non_loopback_http_authorized` passed on each connection, bound to an in-process revision and lost after restart.

## Current gap

- There is no `ApprovalDigest` or `McpServerRecord::approval_digest`.
- `app` has no read/write of `connectors.grants` and no comparison before dispatch (see [`app-connectors-integration`](app-connectors-integration.md)).
- There is no test that "a configuration change invalidates authorization, renaming and enable/disable do not, and header value changes do not".

## Impact

Every startup requires re-approving all stdio servers, or the implementer invents a key inconsistent with the specification; a grant may be misused after the configuration is rewritten externally.

## Suggested next steps

1. Implement the digest function in `mcp.rs`, implemented by [remediation `CN-2`](../../docs/migration/tasks/remediation.md#cn-2); recording and comparison on the `app` side are implemented by [`APP-7`](../../docs/migration/tasks/remediation.md#app-7).
2. Closing condition: `cargo test -p connectors --locked --test integration mcp::approval_digest_tracks_configuration` and `cargo test -p app --locked --test integration connectors_integration::persists_grant_by_digest_and_invalidates_on_change` pass.

## Related

- [connectors module specification](../../docs/architecture/modules/connectors.md#durable-approval)
- [app module specification](../../docs/architecture/modules/app.md#connector-grants-and-approvals)
- [connectors work order](../../docs/migration/tasks/connectors.md#t2-implement-mcp-connections-catalogs-and-calls)
- [remediation CN-2](../../docs/migration/tasks/remediation.md#cn-2)
- [remediation APP-7](../../docs/migration/tasks/remediation.md#app-7)
