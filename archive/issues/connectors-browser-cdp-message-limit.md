# Browsers share one process, so one owner's abnormal CDP traffic affects all owners

Module: connectors

## Background

`chromiumoxide 0.9.1`'s `Connection::connect` hardcodes `max_message_size(None)` and `max_frame_size(None)`, with no injection point, so a single CDP message has no pre-parse limit. The module specification treats this as an explicitly accepted risk and specifies mitigations: an independent browser process and CDP connection per owner, and a fixed 1280×800 viewport. Today `RealBackend` in `crates/connectors/src/browser.rs` has only one `BrowserSlot`, and all owners share one browser process and one CDP connection, isolated only by context per session inside the process.

## Current gap

- There is no independent browser process per owner; a disconnect, hang or process recycling caused by one owner's page affects every owner's session.
- There is no cap of 4 concurrent processes or a path returning `connectors.browser_busy` when exceeded.
- There is no test verifying that "terminating one owner's process does not affect another".

## Impact

CDP failures caused by an abnormal page affect all sessions; the impact is limited to the browser feature, not other connectors or local editing. The residual risk of memory exhaustion is accepted in the specification.

## Suggested next steps

1. Per [browser and live view](../../docs/architecture/modules/connectors.md#browser-and-live-view), change `RealBackend` to one process per owner, implemented by [remediation `CN-7`](../../docs/migration/tasks/remediation.md#cn-7).
2. Closing condition: `cargo test -p connectors --locked --test integration browser::owners_use_separate_processes` passes; `cargo test -p connectors --locked --test integration browser:: -- --ignored` passes on macOS.

## Related

- [connectors module specification](../../docs/architecture/modules/connectors.md#browser-and-live-view)
- [connectors work order](../../docs/migration/tasks/connectors.md#t5-browser-tools-and-live-view)
- [remediation CN-7](../../docs/migration/tasks/remediation.md#cn-7)
- `crates/connectors/src/browser.rs`
