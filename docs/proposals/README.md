# Openflow Technical Proposals

This directory contains active architecture and feature proposals for Openflow. Once a proposal is implemented, its enduring contracts move into the owning specification under [`../architecture/`](../architecture/README.md).

## Plugin System

| Document | Scope |
| --- | --- |
| [Plugin System Implementation Overview](plugin-system/README.md) | Cross-sprint scope, decided boundaries, and delivery sequence for plugins, custom media providers, and browser bridges |
| [Architecture Review](plugin-system/00-review.md) | Technical review of security boundaries, WIT worlds, download attribution, and semantic pipeline alignment |
| [Sprint A: Plugin Kernel](plugin-system/01-plugin-kernel.md) | Local plugin installation, Wasmtime execution, permission grants, settings pages, node actions, and frozen provider ABI |
| [Sprint B: Custom Media Providers](plugin-system/02-custom-media-provider.md) | Declarative templates and Wasm media provider adapters integrated with semantic compilation, generation, pricing, and recovery |
| [Sprint C: Google Flow Bridge](plugin-system/03-google-flow-bridge.md) | Live-site validation gate, managed browser connector, CDP download attribution, and canvas node delivery |
| [Google Flow Bridge Requirements](plugin-system/google-flow-bridge-requirements.md) | Product and interaction requirements for the manually installed Google Flow semi-automatic web bridge plugin |
