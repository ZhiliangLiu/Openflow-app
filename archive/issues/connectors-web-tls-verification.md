# TLS peer verification for web fetching has no end-to-end fixture

Module: connectors

## Background

`crates/connectors/src/web.rs` uses `reqwest`'s `connector_layer` to wrap the `HttpInfo` of `Connected`, checks the actual peer address after connecting, and pins the validated DNS result with a custom `Resolve`. Existing tests use loopback plaintext HTTP; there are no end-to-end samples for `HttpInfo` propagation over TLS connections, certificate verification or proxy isolation.

## Current gap

- There is no controlled TLS server and local CA/certificate fixture.
- Allowed and rejected peer addresses are not verified over TLS connections.
- TLS roots, proxy isolation in `direct` mode, `system_proxy` mode and cancellation teardown are not verified on the three platforms.

## Impact

Peer verification under TLS may be ineffective or bypassable, and there is no complete evidence for web fetching's SSRF boundary; the impact is limited to web fetching.

## Suggested next steps

1. Per [remediation `CN-10`](../../docs/migration/tasks/remediation.md#cn-10), add `crates/connectors/tests/web_tls.rs` and committed PEM fixtures, covering both `direct` and `system_proxy` modes.
2. Closing condition: `cargo test -p connectors --locked --test integration web_tls::` passes on macOS, Windows and Linux, covering allowed peer, wrong peer, certificate failure and proxy paths.

## Related

- [connectors module specification](../../docs/architecture/modules/connectors.md#web-search-and-page-reading)
- [connectors work order](../../docs/migration/tasks/connectors.md#t6-web-search-and-page-reading)
- [remediation CN-10](../../docs/migration/tasks/remediation.md#cn-10)
- `crates/connectors/src/web.rs`
