# Web capabilities have no proxy mode, bounded download or plugin HTTP egress

Module: connectors

## Background

The specification requires `web_fetch.network = direct | system_proxy` (default `direct`; proxy mode checks only literal IPs and host names), with `WebClient::download` handling project bundle and chat image downloads and `WebClient::request` handling plugin HTTP restricted to hosts declared by the plugin. master's fetching left proxy and DNS handling to the runtime, and project bundle downloads switched to a fixed DoH when resolving `198.18.0.0/15`. Today `crates/connectors/src/web.rs` has only `search` and `fetch`, and the fetch client always disables the system proxy.

## Current gap

- There is no `WebNetwork`, `FetchOptions::with_network` or `web_fetch.network` setting.
- There is no `WebClient::download` or `DownloadLimits`, and `app` has no usable project bundle and chat image download.
- There is no `WebClient::request` or `HttpPolicy`, and the plugin HTTP host capability has no implementation path.

## Impact

Users behind Fake-IP or a required proxy cannot fetch web pages; project cloning, chat image import and plugin HTTP have no bounded egress, and callers may bring their own HTTP clients and bypass public-network validation.

## Suggested next steps

1. Implement per [page reading](../../docs/architecture/modules/connectors.md#page-reading) and [search and read contract](../../docs/architecture/modules/connectors.md#search-and-read-contract), implemented by [remediation `CN-5`](../../docs/migration/tasks/remediation.md#cn-5).
2. Closing condition: `cargo test -p connectors --locked --test integration web::` covers `direct` and `system_proxy`, `download` limits and `https_only`, and `request`'s host list and redirects leaving the list.

## Related

- [connectors module specification](../../docs/architecture/modules/connectors.md#page-reading)
- [connectors work order](../../docs/migration/tasks/connectors.md#t6-web-search-and-page-reading)
- [remediation CN-5](../../docs/migration/tasks/remediation.md#cn-5)
- [app-connectors-boundary](app-connectors-boundary.md)
- `crates/connectors/src/web.rs`
