# Openflow Documentation

This directory holds the product user guide, crate architecture contracts, desktop design system, technical proposals, and migration execution records for Openflow. Use the table below to locate the owning document for a topic.

## Documentation Map

| Area | Entry Point | Scope |
| --- | --- | --- |
| Product User Guide | [User Guide](user-guide/README.md) ([English](user-guide/en/README.md) · [简体中文](user-guide/zh-CN/README.md)) | End-user guides for projects, canvas, script editing, 3D Pose Studio, Creative Studio, AI providers, and shortcuts; maintenance rules in [user-guide/AGENTS.md](user-guide/AGENTS.md) |
| Architecture & Module Contracts | [Architecture Index](architecture/README.md) | Crate design specifications and public API contracts under [`architecture/modules/`](architecture/modules/), [Media Playback Architecture](architecture/media-playback.md), and module spec rules in [architecture/AGENTS.md](architecture/AGENTS.md) |
| Desktop UI/UX Design System | [Design Documentation](design/README.md) | Visual language, color and typography tokens, layout, media presentation, interaction patterns, iconography, copy, shared component interfaces, screen goals, and review checklist |
| Proposals & RFCs | [Proposals Index](proposals/README.md) | Active architecture and feature proposals, including the plugin system and custom media providers |
| Plugin Authoring | [Plugin Authoring Guide](plugins/authoring.md) | Manifest, WIT, declarative UI, packaging, install and upgrade rules for third-party plugin authors, with standalone examples under `examples/plugins/` |
| TS-to-Rust Migration & Execution | [Migration Plan](migration/MIGRATION_PLAN.md) | Rewrite scope, dependency selection, compatibility rules, [work orders](migration/tasks/README.md), [design work plan](migration/design-work-plan.md), [design snapshot gallery](migration/design-snapshot-gallery.md), and migration rules in [migration/AGENTS.md](migration/AGENTS.md) |
| Development Build Cache | [Build Cache](development/build-cache.md) | sccache defaults, cache location and size, overrides, and statistics for builds started through `scripts/build.sh` |
| Documentation Rules | [docs/AGENTS.md](AGENTS.md) | Repository-wide standards for writing and maintaining documentation under `docs/` |
