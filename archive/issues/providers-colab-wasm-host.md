# Colab provider and Wasm host

Module: providers

## Background

The old Toonflow Colab adapter repository used `providers/colab.ts` to connect the local `colab-plugin` client to Qwen Image and MiniMax H3. That provider goes through the `/native/image` and `/native/video` task bridge on `127.0.0.1`, and must wait for the service and an explicit readiness check before submitting a task, saving `jobId + kind`, polling status and downloading the binary result; when saving the task ID fails it actively cancels the remote task, and video waits up to 45 minutes. The new application runs no JS, so the decision is to make it a Rust WIT component, exposed through the `plugins` provider world and adapted by `app` to `providers::MediaProviderPlugin`.

## Current gap

`providers` defines only `MediaProviderPlugin`, checkpoints and fake-port tests, with no real Colab component. The `plugins` provider world has not defined exports for generation, recovery, cancellation, descriptors or task data; `HostServices` still lacks a binary HTTP handle, a dynamic `127.0.0.1:<port>` network permission scoped exactly by configuration, configuration and credential injection, and cancellation and deadline propagation. `docs/migration/tasks/plugins.md` does not exist yet, and the Wasm provider assembly in `app` is not implemented.

## Impact

Projects using the old Colab provider cannot generate images or video in the new application for now. Without a real Wasm component, the Wasm path is verified only with fakes, and there is no end-to-end evidence for host permissions, binary transfer or cancellation semantics.

## Suggested next steps

1. First update the provider world and `HostServices` in `docs/architecture/modules/plugins.md`, and add `tasks/plugins.md`; the `providers` side of the contract (`remote_id: Option<String>`, `legacy_task_data`, per-instance bound configuration) is provided by [PRV-1](../../docs/migration/tasks/remediation.md#prv-1).
2. Implement the Rust WIT component and the `app` adapter. Binary results are received by a host handle to avoid copying a 100 MiB video into the plugin's linear memory; the network permission allows only the configured local client origin, not all of localhost.
3. Per [PRV-9](../../docs/migration/tasks/remediation.md#prv-9), use a scripted fake in `providers` to reproduce the commit, poll, recovery, continue-after-save-failure (without cancelling the remote task), cancel-without-cancelling-remote and retry scenarios from the old `providers.test.mjs`, as the component's behavioral baseline.
4. Closing condition: `cargo test -p providers --locked --test integration plugin_port::` passes; the real Colab component passes the same scenarios in the `app` integration test.

## Related

- [providers module specification](../../docs/architecture/modules/providers.md)
- [providers work order](../../docs/migration/tasks/providers.md)
- [remediation work order PRV-1](../../docs/migration/tasks/remediation.md#prv-1)
- [remediation work order PRV-9](../../docs/migration/tasks/remediation.md#prv-9)
- [plugins module specification](../../docs/architecture/modules/plugins.md)
