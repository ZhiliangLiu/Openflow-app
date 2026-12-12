# The app public contract is inconsistent with the connector, task and settings contracts

Module: app

## Background

The specification lists the connectors' five `AppHandle` methods and `ConnectorOperationResult`, the unified return `TaskHandle<T>`, `update_settings` with an expected revision, `ApprovalRequest`, `PendingApproval`, `ConnectorGrant`, and the `PlatformPorts` port set. Today `crates/app/src/contracts.rs` has only project and canvas types, `PlatformPorts` is an empty struct, and the plan of having multiple tasks each modify shared files would create conflicts.

## Current gap

- `contracts.rs` lacks the types and method declarations above.
- There is no `adapters.rs` and no stub files for port adapters; `app.rs` contains state, startup and watching together and cannot be split by task.
- `Cargo.toml` lacks the `connectors` dependency and the `futures` needed by tests.

## Impact

Assembly tasks will modify shared files at the same time and conflict, the public contract is inconsistent with the specification, and consumers cannot code against the contract.

## Suggested next steps

1. [remediation `APP-1`](../../docs/migration/tasks/remediation.md#app-1) completes the scaffolding in one pass: move state and startup code, declare all public types and method stubs, and create adapter stubs.
2. Closing condition: `cargo build -p app --locked` and `cargo test -p app --locked --test save_chain` pass, and `cargo metadata --locked --no-deps --format-version 1` shows that `app` does not depend on `gpui`, `ui` or `library/*`.

## Related

- [app module specification](../../docs/architecture/modules/app.md#contracts)
- [app work order](../../docs/migration/tasks/app.md)
- [connectors module specification](../../docs/architecture/modules/connectors.md#host-assembly-contract)
- [remediation APP-1](../../docs/migration/tasks/remediation.md#app-1)
- `crates/app/src/contracts.rs`
