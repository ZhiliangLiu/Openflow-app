# Plugin HTTP, project package download and chat image download have no app-side implementation

Module: app

## Background

The four module documents now agree: `connectors` defines no ports, and approvals are registered by `app`; HTTP egress consists only of `connectors::WebClient`'s four kinds search, `fetch`, `download` and `request`; plugin HTTP is limited to the hosts declared in the manifest, and project packages and chat images go through `WebClient::download`. The code has not caught up: `WebClient` lacks `download` and `request` (see [`connectors-web-egress`](connectors-web-egress.md)), and `app` lacks project cloning, chat image import and HTTP adaptation for plugin `HostServices`.

## Current gap

- `app` has no implementation of `clone_project` or `import_chat_image`.
- `app` has no `plugin_http` adapter, so plugin HTTP has no egress.
- There is no `ApprovalRequest` registration path.

## Impact

Plugins have no usable capability when they need HTTP or project package downloads; this affects the assembly of `app`, `plugins` and `workspace`, but not the `connectors` internals.

## Suggested next steps

1. Complete [`CN-5`](../../docs/migration/tasks/remediation.md#cn-5) first, then implement [`APP-6`](../../docs/migration/tasks/remediation.md#app-6) (download and import) and [`APP-8`](../../docs/migration/tasks/remediation.md#app-8) (plugin HTTP).
2. Closing condition: the clone and chat image cases in `cargo test -p app --locked --test integration route_entrypoints::` and the plugin HTTP cases in `cargo test -p app --locked --test integration connectors_integration::` pass.

## Related

- [connectors module specification](../../docs/architecture/modules/connectors.md#boundaries-what-this-module-does-not-do)
- [connectors module specification](../../docs/architecture/modules/connectors.md#host-assembly-contract)
- [app module specification](../../docs/architecture/modules/app.md#legacy-route-entries)
- [plugins module specification](../../docs/architecture/modules/plugins.md)
- [workspace module specification](../../docs/architecture/modules/workspace.md)
- [remediation CN-5](../../docs/migration/tasks/remediation.md#cn-5)
- [remediation APP-6](../../docs/migration/tasks/remediation.md#app-6)
- [remediation APP-8](../../docs/migration/tasks/remediation.md#app-8)
- [connectors work order](../../docs/migration/tasks/connectors.md#t7-application-assembly-and-headless-acceptance)
