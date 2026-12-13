# Capability boundaries of declarative template v1

Module: providers

## Background

Template v1 supports only fixed HTTP methods, JSON Pointer mapping, GET polling, no-credential/Bearer/fixed-request-header authentication, and artifact sources that are same-origin or explicitly listed in `assetOrigins`; it does not support scripts, dynamic destinations, cancellation requests, model list fetching or idempotent replay. The module specification has frozen version 1 and lists the capability boundary table; complex providers use built-in Rust or Wasm.

## Current gap

No test proves the boundaries are enforced: there is no case asserting whether out-of-boundary template fields (multipart, expressions, POST polling, remote model lists) are rejected rather than silently ignored. The old version's manual media model fetching from `modelsUrl` has no counterpart in templates; whether to add a remote model list is an open question in the module specification and needs the owner to decide after inventorying actual providers.

## Impact

Providers that need POST polling, signing algorithms, query-parameter authentication, dynamic model lists or remote cancellation cannot migrate on templates alone; if the boundaries are not enforced, user-authored templates are silently degraded instead of clearly rejected.

## Suggested next steps

1. In [PRV-4](../../docs/migration/tasks/remediation.md#prv-4), add a rejection case for every row of the boundary table, with the error `InvalidConfig`.
2. The owner decides whether a new template version is needed based on an inventory of actual providers; if so, add a design then, without extending within version 1.
3. Closing condition: `cargo test -p providers --locked --test integration template_adapter::` passes, with one corresponding rejection case for each boundary item.

## Related

- [providers module specification](../../docs/architecture/modules/providers.md)
- [providers work order](../../docs/migration/tasks/providers.md)
- [remediation work order PRV-4](../../docs/migration/tasks/remediation.md#prv-4)
