# Popup page policy is installed only during tab polling, so the first top-level request window is too large

Module: connectors

## Background

The module specification requires installing a `Fetch` check for a popup page immediately when the browser-level `EventTargetCreated` event arrives, and explicitly accepts the residual window between target creation and `Fetch` activation. `chromiumoxide`'s `Browser::event_listener::<EventTargetCreated>()` is public. Today `sync_tabs` in `crates/connectors/src/browser.rs` calls `context_pages` to poll targets and enables `Fetch` through `install_page` only when one is discovered, so a popup page may have completed several requests before polling.

## Current gap

- There is no subscription to `EventTargetCreated` that installs the policy immediately in the event handler.
- There is no case asserting that an illegal popup page's first request has at most the window the specification accepts.

## Impact

A page can make a popup issue a top-level request outside the policy, with a window that depends on polling timing; the impact is limited to browser features and does not involve local file writes or other connectors.

## Suggested next steps

1. Subscribe to `EventTargetCreated` in `browser.rs` and install the check immediately, implemented by [remediation `CN-7`](../../docs/migration/tasks/remediation.md#cn-7); keep the residual window as an explicit decision in the specification.
2. Closing condition: the fake-backend case in `cargo test -p connectors --locked --test integration browser::` asserts installation as soon as the event arrives; `cargo test -p connectors --locked --test integration browser:: -- --ignored` passes on macOS, and the number of requests from the illegal popup page in the local server log matches the specification.

## Related

- [connectors module specification](../../docs/architecture/modules/connectors.md#browser-and-live-view)
- [connectors work order](../../docs/migration/tasks/connectors.md#t5-browser-tools-and-live-view)
- [remediation CN-7](../../docs/migration/tasks/remediation.md#cn-7)
- `crates/connectors/src/browser.rs`
