# Openflow

Openflow is a native desktop application for macOS, Windows, and Linux built with Rust and GPUI for AI-assisted visual storytelling.

It combines semantic project modeling, an infinite node canvas, a rich-text script editor, 3D Pose Studio, Creative Studio workflows, and multi-provider AI orchestration in a local-first workspace.

This branch (`rust`) is the native Rust rewrite. The previous TypeScript/Vue version lives on `master` and serves as the reference for legacy behavior and data formats.

## Quick Start

```sh
# Launch the desktop application
./scripts/run.sh

# Build the workspace
./scripts/build.sh

# Run workspace tests
cargo test
```

## Documentation

* **User Guide**: [English](docs/user-guide/en/README.md) | [简体中文](docs/user-guide/zh-CN/README.md)
* **Full Documentation Index**: [docs/README.md](docs/README.md)
* **Architecture & Module Contracts**: [docs/architecture/README.md](docs/architecture/README.md)
* **Design System**: [docs/design/README.md](docs/design/README.md)
* **Migration Plan**: [docs/migration/MIGRATION_PLAN.md](docs/migration/MIGRATION_PLAN.md)
* **Contributor & Agent Rules**: [AGENTS.md](AGENTS.md), [docs/AGENTS.md](docs/AGENTS.md), [docs/user-guide/AGENTS.md](docs/user-guide/AGENTS.md), [docs/migration/AGENTS.md](docs/migration/AGENTS.md)

## License

[Apache-2.0](LICENSE)
