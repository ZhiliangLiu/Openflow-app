# Migration gaps

Each file in this directory records one migration gap that is not yet implemented, not yet verified, or deliberately deferred, and explains its background, impact and suggested way to close it. Writing and fix rules are in [`AGENTS.md`](AGENTS.md). When adding a gap, copy the style of an existing file and register it in the index below; do not mix several gaps in one file.

| File | Module | Gap |
|---|---|---|
| [`agent-automation-model-config.md`](agent-automation-model-config.md) | agent | Automation runs use a fixed protocol and context limit, without parsing real provider model configuration. |
| [`agent-cross-platform-verification.md`](agent-cross-platform-verification.md) | agent | Data-root lease, sleep/wake recovery, time zones and exit deadline are verified only on macOS. |
| [`agent-event-resubscribe-coverage.md`](agent-event-resubscribe-coverage.md) | agent | There are no concurrency cases for snapshot and event resubscription, lag recovery, in-flight questions and terminal states. |
| [`agent-image-attachment-persistence.md`](agent-image-attachment-persistence.md) | agent | `openflowImageAttachment` and `openflowImageOffload` are read-only; there is no write path for new images or budget-driven offload. |
| [`agent-legacy-fixtures.md`](agent-legacy-fixtures.md) | agent | Legacy automation fixtures are still synthetic samples and lack real recordings. |
| [`agent-logging-redaction.md`](agent-logging-redaction.md) | agent | Log fields have no regression tests proving prompts, replies, attachment bodies and tool arguments do not leak. |
| [`agent-mentions-snapshot.md`](agent-mentions-snapshot.md) | agent | Mentions have no validation or snapshot, and video attachments have no request projection. |
| [`agent-patch-grammar.md`](agent-patch-grammar.md) | agent | `apply_patch` supports only a core subset of Codex patch syntax. |
| [`agent-prompt-snapshot.md`](agent-prompt-snapshot.md) | agent | System-prompt conditional blocks, interpolation and length limits have no snapshot acceptance. |
| [`agent-run-preparation.md`](agent-run-preparation.md) | agent | Run preparation lacks session naming, thinking-level semantics, skill commands and resource priority. |
| [`agent-spawn-wait.md`](agent-spawn-wait.md) | agent | `spawn_agent` returns only after the child agent finishes; there is no parallel spawn path. |
| [`agent-session-list-full-loads.md`](agent-session-list-full-loads.md) | agent | The session list reads complete JSONL files one by one, so the history panel for large sessions is expensive. |
| [`agent-team-definition.md`](agent-team-definition.md) | agent | Team definitions, subAgent parameters and tool intermediate progress differ from the old version. |
| [`agent-team-peer-messaging.md`](agent-team-peer-messaging.md) | agent | Team `listAgents`, `sendAgentMessage`, peer-message persistence and `inputRequired` are not wired up. |
| [`agent-temporary-session.md`](agent-temporary-session.md) | agent | There is no temporary session for AI scene setup. |
| [`agent-text-attachment-inlining.md`](agent-text-attachment-inlining.md) | agent | Plain-text attachment bodies do not enter the context, and the old version's size and character limits are missing. |
| [`app-connectors-boundary.md`](app-connectors-boundary.md) | app | The connector boundary is inconsistent with the described HTTP and approval wiring for app, plugins and workspace. |
| [`app-connectors-integration.md`](app-connectors-integration.md) | app | `app` has not wired connector settings, authorization, task operations, browser views and agent tools. |
| [`app-lock-directory-platforms.md`](app-lock-directory-platforms.md) | app | Lock directories are resolved on all three platforms; project-lock contention on Windows/Linux and the Windows lease are unverified. |
| [`app-macos-target-check.md`](app-macos-target-check.md) | app | The build host has no Apple SDK, so `cargo check` and `cargo clippy` for `aarch64-apple-darwin` and the macOS-only `cfg` paths are not checked. |
| [`app-project-trash-host-verification.md`](app-project-trash-host-verification.md) | app | Moving a deleted project to the macOS Trash or Windows Recycle Bin is not exercised by tests or on the build host. |
| [`app-wasm-media-provider-registry.md`](app-wasm-media-provider-registry.md) | app | Installed Wasm media provider plugins are never registered for generation, and WIT 1.0.0 lacks reference reads, raw uploads and large staged results. |
| [`canvas-app-ui-integration.md`](canvas-app-ui-integration.md) | canvas | GPUI operations, real clipboard tokens, asset authorization and conflict/cancel integration are not accepted. |
| [`canvas-layout-verification.md`](canvas-layout-verification.md) | canvas | Layout verification covers only small single-line graphs; multi-line and tall components and `rust-sugiyama` geometry on all three platforms are not covered. |
| [`canvas-performance.md`](canvas-performance.md) | canvas | Parse, edit, undo and save time and memory for 2k/5k nodes are unmeasured. |
| [`connectors-cross-platform-verification.md`](connectors-cross-platform-verification.md) | connectors | MCP and browser child processes are verified only on macOS. |
| [`connectors-live-service-verification.md`](connectors-live-service-verification.md) | connectors | There is no redacted integration testing against real MCP, A2A and search services. |
| [`connectors-web-tls-verification.md`](connectors-web-tls-verification.md) | connectors | Web fetching has no end-to-end fixture for TLS peer verification. |
| [`logging-diagnostics-export.md`](logging-diagnostics-export.md) | logging | Diagnostic export time, peak memory, compression and cancellation near the capacity threshold are unverified. |
| [`logging-event-vocabulary.md`](logging-event-vocabulary.md) | logging | The logging message and field allow-list is hardcoded, so almost all business-crate events are dropped. |
| [`logging-performance.md`](logging-performance.md) | logging | GPUI production load, queue saturation, slow-disk latency and keyword `LIKE` queries are unmeasured. |
| [`logging-platform-coverage.md`](logging-platform-coverage.md) | logging | Windows/Linux permissions, WAL, file locking, exit deadline and power loss are untested on real hardware. |
| [`plugins-media-audio-transcode.md`](plugins-media-audio-transcode.md) | plugins | Media provider plugins have no host audio conversion, so they return only the upstream format (for example WAV, not MP3). |
| [`providers-anthropic-empty-tool-result-text.md`](providers-anthropic-empty-tool-result-text.md) | providers | Anthropic tool results and assistant messages write empty text blocks, which the old version never sent. |
| [`providers-anthropic-redacted-thinking.md`](providers-anthropic-redacted-thinking.md) | providers | The Anthropic stream drops `redacted_thinking`, so later requests cannot replay it verbatim. |
| [`providers-builtin-model-scope.md`](providers-builtin-model-scope.md) | providers | The first built-in set covers only Seedance 2.5 and Seedream 5.5; other models rely on the user overriding the model ID, and there are no pricing, balance or update checks. |
| [`providers-chat-tool-call-index.md`](providers-chat-tool-call-index.md) | providers | When a Chat Completions chunk lacks `index` it is assigned to 0; parallel tool calls are merged and the stream then fails with `BadResponse`. |
| [`providers-colab-wasm-host.md`](providers-colab-wasm-host.md) | providers | The Colab provider is not yet a Rust WIT component; the `plugins` provider world and the host's binary HTTP, local port permission, configuration injection and cancellation capabilities are undefined. |
| [`providers-cross-platform-network.md`](providers-cross-platform-network.md) | providers | TLS, proxy and cancellation are verified only locally on macOS; Windows and Linux have no matching replay results. |
| [`providers-legacy-checkpoint.md`](providers-legacy-checkpoint.md) | providers | The recovery path for complete old checkpoints and `app` task records is unverified, and the old Colab `jobId + kind` recovery data is not wired up. |
| [`providers-legacy-typescript-migration.md`](providers-legacy-typescript-migration.md) | providers | Old `.ts` provider files are kept but not executable; there is no migration entry point that selects built-in/template/Wasm by ID, and no replacement update flow. |
| [`providers-performance-metrics.md`](providers-performance-metrics.md) | providers | There are no measurement records for first-event latency, peak memory of a 100 MiB download, and cancellation teardown time. |
| [`providers-real-protocol-fixtures.md`](providers-real-protocol-fixtures.md) | providers | The three protocols use synthetic SSE constructed from documentation; there are no redacted recordings from real providers or evidence of manual integration testing. |
| [`node-graph-performance-baseline.md`](node-graph-performance-baseline.md) | node-graph | Frame time and port queries for 2k/5k have not been compared with the old baseline. |
| [`node-graph-platform-verification.md`](node-graph-platform-verification.md) | node-graph | Input and rendering in real windows on Windows and Linux are not accepted. |
| [`providers-template-protocol-scope.md`](providers-template-protocol-scope.md) | providers | Declarative templates support only JSON POST, GET polling with exact statuses, fixed reference shapes and array URL results. |
| [`rich-text-ime-candidate-window.md`](rich-text-ime-candidate-window.md) | rich-text | The candidate window of a real Chinese input method is not verified on all three platforms. |
| [`rich-text-ime-macos-verification.md`](rich-text-ime-macos-verification.md) | rich-text | Pinyin composition placeholder and caret behavior in the AI chat composer is covered only by test input, not the macOS system input method. |
| [`rich-text-performance-baseline.md`](rich-text-performance-baseline.md) | rich-text | Performance for a 100,000-character document and long tables has not been compared with the old baseline. |
| [`rich-text-platform-verification.md`](rich-text-platform-verification.md) | rich-text | Real windows, input methods and high DPI on Windows and Linux are not accepted. |
| [`rich-text-screen-reader-verification.md`](rich-text-screen-reader-verification.md) | rich-text | Table navigation and selection have not been verified with a real screen reader. |
| [`scene-wgpu-31.md`](scene-wgpu-31.md) | scene | wgpu stays on 30.x because GPUI still requires wgpu ^30; moving alone would link two wgpu versions. |
| [`theme-platform-verification.md`](theme-platform-verification.md) | theme | Window and system appearance on Windows and Linux are not accepted. |
| [`ui-gpu-bench-host-verification.md`](ui-gpu-bench-host-verification.md) | ui | The canvas and chat frame-budget benchmarks and the canvas performance-log overhead cannot be verified on the headless build host. |
| [`ui-media-provider-source-management.md`](ui-media-provider-source-management.md) | ui | The Media Models page lacks template import preview, live test runs and source switching between built-in, template and plugin sources. |
| [`ui-real-window-performance.md`](ui-real-window-performance.md) | ui | There are no records of real-window performance and resource reclamation for large canvases, million-character sessions, continuous video and off-screen previews. |
| [`ui-prototype-verification.md`](ui-prototype-verification.md) | ui | There is no light/dark screenshot record of the first round of 114 frames; the two C6 frames must be checked after real video playback is wired up. |
| [`ui-platform-verification.md`](ui-platform-verification.md) | ui | There are no real-machine records for macOS, Windows and Linux covering input methods, DPI, menus, protocol forwarding, single instance and installation lifecycle. |
| [`workspace-performance.md`](workspace-performance.md) | workspace | The cost of enumerating 100,000 entries, reading 1 GB and linear alias scanning is unmeasured. |
| [`workspace-platform-coverage.md`](workspace-platform-coverage.md) | workspace | Windows/Linux, case-sensitive APFS, ACLs, power loss and external-modification races are unverified. |
| [`workspace-published-file-mode.md`](workspace-published-file-mode.md) | workspace | The write interface lacks WriteOptions and owner_only, and publication modes for copy, import and extraction have no unified tests. |

Module documents and work orders no longer duplicate gap records; this directory is the only entry point.
