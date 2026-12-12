# Openflow Architecture and Module Contracts

This directory owns the crate-level design specifications, public API contracts, and cross-cutting architecture references for the Rust desktop application. Rules for writing and updating module specifications live in [AGENTS.md](AGENTS.md).

## Cross-Cutting Architecture

| Document | Scope |
| --- | --- |
| [Media Playback](media-playback.md) | Platform media playback backends, decoding pipeline, audio/video synchronization, and caching |
| [Module Spec Rules](AGENTS.md) | Required structure, contract rules, `master` reference rules, and review checklist for module documents |

## Business Crates (`crates/`)

| Module | Location | Scope |
| --- | --- | --- |
| [agent](modules/agent.md) | `crates/agent/` | Agent turn loop, tool framework, macOS sandbox, session storage, teams, subagents, and automation scheduling |
| [app](modules/app.md) | `crates/app/` | Composition root, project lifecycle and transactions, task snapshots, approvals, and cross-module coordination |
| [canvas](modules/canvas.md) | `crates/canvas/` | Canvas document model, layout commands, clipboard, queries, and file patches |
| [connectors](modules/connectors.md) | `crates/connectors/` | Outbound MCP, A2A remote teams, browser CDP, web search, and page fetching |
| [local-models](modules/local-models.md) | `crates/local-models/` | Local model catalog, downloads, in-process inference, and speech processing |
| [logging](modules/logging.md) | `crates/logging/` | Structured log capture, redaction, SQLite retention, live queries, and diagnostic export |
| [media](modules/media.md) | `crates/media/` | Media probing, playback, waveforms, previews, transcoding, frame analysis, and video export |
| [plugins](modules/plugins.md) | `crates/plugins/` | Wasmtime plugin host, WIT worlds, permission grants, plugin data, and declarative UI |
| [previz](modules/previz.md) | `crates/previz/` | 3D blockout scene model, satellite Bevy editor process, pipe protocol, and export |
| [project-model](modules/project-model.md) | `crates/project-model/` | Semantic project format, incremental index, reference DSL, slot compilation, and dependency fingerprints |
| [providers](modules/providers.md) | `crates/providers/` | Multi-provider text streaming protocols, media generation tasks, checkpoints, and templates |
| [scene](modules/scene.md) | `crates/scene/` | Offscreen wgpu panorama, lighting, and multi-angle preview rendering |
| [text](modules/text.md) | `crates/text/` | Document formats, encoding detection, original-text preservation, and text extraction |
| [types](modules/types.md) | `crates/types/` | Shared identifiers, stable error and stage codes, task events, cancellation tokens, and `AppError` |
| [ui](modules/ui.md) | `crates/ui/` | Binary entry point, GPUI views, input handling, localization, system integration, and `PlatformPorts` |
| [workspace](modules/workspace.md) | `crates/workspace/` | Directory capabilities, atomic writes, project leases, file watching, local Git operations, and global settings |

## Shared UI Libraries (`library/`)

| Module | Location | Scope |
| --- | --- | --- |
| [node-graph](modules/node-graph.md) | `library/node-graph/` | GPUI infinite node-canvas control, viewport, hit testing, virtualization, and minimap |
| [rich-text](modules/rich-text.md) | `library/rich-text/` | GPUI rich-text editor with CJK IME support, structured Markdown/HTML editing, and source-range write-back |
| [theme](modules/theme.md) | `library/theme/` | Style, palette, and light/dark appearance tokens and GPUI Kit theme projection |
