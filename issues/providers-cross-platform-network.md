# TLS, proxy and cancellation verification on Windows and Linux

Module: providers

## Background

Currently the local `wiremock` and unit/integration tests run only on macOS. `reqwest` uses `rustls-tls`, a feature that carries only the built-in webpki root certificates; using the system trust store (enterprise root certificates) requires `rustls-tls-native-roots`. The proxy is read from environment variables, and cancellation covers text streams, polling and downloads.

## Current gap

No test runs on Windows or Linux; environment-variable proxies, certificate chains, long-lived SSE and connection shutdown after cancelling a 100 MiB download are also unverified. Whether to switch to the system trust store has not been decided (see the module specification's open questions).

## Impact

Enterprise proxies, self-signed or enterprise root certificates and connection shutdown behavior on Windows/Linux may differ from macOS, especially for long-lived SSE and cancelling a 100 MiB download; users see connection failures and cannot troubleshoot them themselves.

## Suggested next steps

1. Per [remediation work order PRV-7](../docs/migration/tasks/remediation.md#prv-7), add local proxy and cancellation scenario tests that do not depend on the internet.
2. Run once each on Windows, Linux and macOS, recording the TLS root source, proxy environment variables, connection shutdown and cancellation teardown results, and write the differences into this file.
3. Closing condition: `cargo test -p providers --locked --test platform_network` passes on all three platforms, and the recorded differences have a resolution; whether to switch trust roots is decided by the owner in the module specification.

## Related

- [providers module specification](../docs/architecture/modules/providers.md)
- [providers work order](../docs/migration/tasks/providers.md)
- [remediation work order PRV-7](../docs/migration/tasks/remediation.md#prv-7)
