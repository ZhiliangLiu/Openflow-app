# The browser ignores HTTPS certificate errors by default

Module: connectors

## Background

`chromiumoxide 0.9.1`'s `HandlerConfig::default()` sets `ignore_https_errors: true`, `Browser::connect` uses that default, and the target's `NetworkManager` consequently sends `Security.setIgnoreCertificateErrors(true)`. `HandlerConfig` and `Browser::connect_with_config` are public. The specification requires the browser to verify HTTPS certificates. The startup path in `crates/connectors/src/browser.rs` calls `Browser::connect(&websocket)`.

## Current gap

- The browser silently accepts every certificate error (expired, hostname mismatch, self-signed).
- There is no test that navigation is rejected on a site with a self-signed certificate.

## Impact

HTTPS sites visited by the agent or user through the browser give no warning under a man-in-the-middle attack, and credentials entered in the session can be stolen; this is a security defect. The impact is limited to the browser feature.

## Suggested next steps

1. Per [remediation `CN-1`](../../docs/migration/tasks/remediation.md#cn-1), switch to `Browser::connect_with_config` and set `ignore_https_errors: false`, mapping certificate errors to `connectors.browser_navigation_failed`.
2. Closing condition: `cargo test -p connectors --locked --test integration browser::tls_errors_fail_navigation` passes; `cargo test -p connectors --locked --test integration browser:: -- --ignored` passes on macOS.

## Related

- [connectors module specification](../../docs/architecture/modules/connectors.md#browser-and-live-view)
- [connectors work order](../../docs/migration/tasks/connectors.md#t5-browser-tools-and-live-view)
- [remediation CN-1](../../docs/migration/tasks/remediation.md#cn-1)
- `crates/connectors/src/browser.rs`
