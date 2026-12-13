# Openflow native desktop rewrite plan

## 1. Goals, metrics and scope

### 1.1 Goals

Rewrite Openflow in Rust + GPUI and converge the product into a native desktop application on Windows, macOS and Linux. The official release runs local business logic directly in the desktop process, removing Electrobun, WebView, the Bun/JS runtime, Express routes, local HTTP listeners and the browser authoring entry point. **The official release contains no JS runtime.**

Motivation: reduce performance and memory overhead; unify the technology stack on Rust.

The two changes are pursued within one project: first fix the pure desktop architecture, then complete the Rust migration and the removal of the Server feature by feature, with each feature path wired directly to in-process interfaces. `master` (called "the legacy version" in documents) serves during development as a behavioral reference, and can temporarily still serve unmigrated features.

### 1.2 Metrics (measure the baseline first, then set targets)

First measure the following baselines on the legacy Electrobun version of `master` with the same device, then set the native targets from them as the basis for the acceptance in §4 and §5:

- Frame time for dragging and zooming a large canvas (for example 2k / 5k nodes)
- Input response latency during a long thinking stream
- Idle and peak memory
- Cold start time
- Installer size

### 1.3 Scope

- Continue using this repository. All Rust code lands on the `rust` branch, and the `master` branch serves as the reference for behavior and data formats; after the native version passes acceptance, switch the default branch and the release, and keep a Git tag for the last TS/Vue version.
- Mobile, a standalone Server entry point, the cloud community and the online plugin marketplace are out of migration scope. Multi-tenancy (web administration, accounts, gateways, billing) is out of scope for this project, and the native version keeps no interface for it.
- The desktop application continues to actively call model providers, external browsers, remote MCP and other services. FFmpeg, browsers and executors that need isolation may continue to run as child processes. MCP and A2A inbound services exit with the HTTP host; if an external program needs to control the desktop application in the future, process communication and authorization interfaces are designed separately.

### 1.4 Items to confirm

- **Inbound services**: after removing MCP / A2A inbound, whether any users treat Openflow as an MCP Server, and whether this feature regression is acceptable.
- **Aligning the legacy feature scope**: agree on a point in time for alignment, or maintain a feature alignment list, so the native version does not fall permanently behind while both sides are developed at once.
- **Breaking plugin changes**: see §3.1.

## 2. Rust application structure

One Cargo workspace, one crate per business module. `app` composes the modules, and `ui` owns the main window and interaction. The [Previz editor](../architecture/modules/previz.md#process-and-window) uses a satellite process supervised by `app` and ships with the desktop application. Module documents record contracts and acceptance criteria and stay consistent with the implementation. The table below records the target dependency direction; the workspace inventory is checked with `cargo metadata --locked --no-deps --format-version 1`.

- Dependency rules, port injection, the contract process and independent delivery are in the [migration rules](AGENTS.md).
- Responsibilities, interfaces, `master` reference locations and acceptance for each module are in the table below.

### 2.1 Crate breakdown

Semantic modules consume pure data, and internal dependencies are limited to `types` and `logging`. `app` adapts `text`, `canvas`, `workspace`, `media` and `providers`; `ui` obtains immutable snapshots and commands through `app`. `workspace` uses in-process Git.

| crate | Responsibilities | Allowed internal dependencies | Document |
|---|---|---|---|
| `logging` | P0 logging and diagnostics infrastructure. SQLite retains 7 days by default; the database and WAL together trigger soft cleanup, and the drop count and degraded state are exposed. | None | [logging](../architecture/modules/logging.md) |
| `types` | Identifiers, stable error and stage codes, task events, cancellation tokens and the generic `AppError`. Serialization is limited to fields actually exchanged or persisted. | None | [types](../architecture/modules/types.md) |
| `canvas` | Versioned canvas views, layout commands and file patches. Undo is managed centrally by `app`. | types, logging | [canvas](../architecture/modules/canvas.md) |
| `workspace` | Directory capabilities, file revisions, transactional publishing, workspace watching, local Git object and index operations, global settings. | types, logging | [workspace](../architecture/modules/workspace.md) |
| `project-model` | Project semantic format, incremental index, reference DSL, slot compilation and dependency fingerprints. | types, logging | [project-model](../architecture/modules/project-model.md) |
| `agent` | Openflow's turn loop, tool framework, command and patch tools, the macOS sandbox and subagents; the Seatbelt policy comes from Codex. Session recording logs, context, model streams, teams, automation scheduling and recovery are written by Openflow. Required capabilities are injected through ports. | types, providers, logging | [agent](../architecture/modules/agent.md) |
| `providers` | Text protocols, media generation and queries, checkpoints and duplicate submission control. | types, logging | [providers](../architecture/modules/providers.md) |
| `media` | Recording, playback, probing, preview, transcoding, export. | types, logging | [media](../architecture/modules/media.md) |
| `local-models` | Model catalog, download, in-process inference and speech processing. | types, logging | [local-models](../architecture/modules/local-models.md) |
| `text` | Document formats, encoding, original-text bytes, supported text round trips and document extraction. | types, logging | [text](../architecture/modules/text.md) |
| `connectors` | Outbound MCP, A2A, browser CDP, web search and fetching. | types, logging | [connectors](../architecture/modules/connectors.md) |
| `plugins` | Wasmtime host, WIT, permissions, plugin data and declarative UI. | types, logging | [plugins](../architecture/modules/plugins.md) |
| `scene` | Panorama, lighting and multi-angle previews. A standalone wgpu device whose initial output is CPU preview frames. | types, logging | [scene](../architecture/modules/scene.md) |
| `previz` | Track E. Scene, navigation and camera editing; the satellite process owns its own Bevy window. | types, logging | [previz](../architecture/modules/previz.md) |
| `app` | Composition root. Assembles business modules, maintains task snapshots and approvals, and coordinates saving, recovery and cross-module flows. | types, logging, business crates | [app](../architecture/modules/app.md) |
| `ui` | Executable entry point, GPUI views and input, system integration and declarative plugin rendering. Business operations go through `app`. | app, logging, general UI packages | [ui](../architecture/modules/ui.md) |

`logging` writes independently to its own log directory. `types` and general-purpose packages do not depend on `logging`. The other business crates log through the interface exported by `logging`. Modules collaborate through consumer ports, adapted by `app`. The only direct dependency between regular business modules is `agent → providers`.

### 2.2 `library/` general-purpose packages

`node-graph` and `rich-text` are in-house general-purpose control packages; reference projects and license rules are in [§3.3](#33-reference-projects-for-in-house-controls). `theme` is visual infrastructure that `ui` and other general UI packages depend on. Legacy formats, project paths, undo and node business logic stay in their respective business crates.

| Package | Validation direction | Consumers | Document |
|---|---|---|---|
| `node-graph` | In-house GPUI infinite canvas control: controlled graph, hit testing, resident graph data, and interaction performance at 2k/5k nodes. | `ui` | [node-graph](../architecture/modules/node-graph.md) |
| `theme` | Three-layer tokens for style, palette and light/dark mode, composing a single source of appearance and projecting it onto the GPUI Kit `Theme`. The Kit `Theme` has only single-layer colors and corner radii, lacking style-layer tokens, canvas semantic colors and shadow parameters, and `node-graph` and `rich-text` cannot depend on crates under `crates/`. | `ui`, `node-graph`, `rich-text` | [theme](../architecture/modules/theme.md) |
| `rich-text` | In-house GPUI rich-text editor: Chinese input methods, structured editing, complex tables and source block write-back. | `ui`. If a general document tree is truly necessary, evaluate use by `text` and update the dependency table and module contracts at the same time | [rich-text](../architecture/modules/rich-text.md) |

## 3. Module migration and dependency selection

First filter candidates that are compatible with legacy behavior and formats and acceptable in license and target platforms, then prefer the most popular ready-made library among them. Star counts are used to compare similar candidates and are reviewed together with maintenance activity and release reproducibility. The checks in the table are based on repositories, release records and API documentation as of **2026-12-05 (Singapore time)**; the maintenance date is the most recent push or the stated release date. The platform column distinguishes upstream claims from prototypes still to be run. Re-check before introducing a dependency; Git dependencies are pinned to an exact `rev`. The candidates in the table still await acceptance by this project.

| Area and candidates | Stars, maintenance activity and license | Platform notes | Conditions for use |
|---|---|---|---|
| [GPUI Kit 0.12.0 + GPUI](https://gpui-kit.com/docs/installation/) | Kit 21,962★, Zed 96,387★, both pushed 12-04. Released `gpui-kit` and `gpui-pre 0.3.15` are Apache-2.0 | The upstream installation guide covers macOS 15+, Windows 10+ MSVC, Linux Wayland/X11 | Prefer using them as a pair per the Kit release list, reusing its `TextView` and source editor. Run windows, menus, IME and high DPI on all three platforms, confirm with `cargo tree` that GPUI and its companion crates come from one source, and use native windows in release features. |
| [markdown 1.0.0](https://github.com/wooorm/markdown-rs), [html5ever 0.27](https://github.com/servo/html5ever), `markup5ever_rcdom` 0.3, `unicode-segmentation` | markdown-rs 1,602★, pushed 2025-04-23, MIT; html5ever is MIT or Apache-2.0 (checked 2026-12-07). All four are already non-optional dependencies of GPUI Kit `gpui-base` and add no new packages | Pure Rust, built with GPUI Kit on all three platforms | `rich-text` uses `markdown` to parse a block tree with byte offsets, matching the block boundaries of the `TextView` preview; legacy mixed HTML uses `html5ever` and `markup5ever_rcdom`. The alternative `pulldown-cmark` (2,773★, pushed 2026-11-30, MIT, `into_offset_iter` provides offsets) is more active but adds a dependency and differs from the preview parser; `comrak` (BSD-2-Clause) provides only row and column positions. If `markdown` stays unmaintained and cannot follow Kit upgrades, switch to `pulldown-cmark` and update this table in the same change. |
| [rust-sugiyama 0.4.0](https://docs.rs/rust-sugiyama/0.4.0/rust_sugiyama/fn.from_graph.html) | 28★, released 2025-09-21, MIT | Pure Rust graph layout; building on all three platforms to be verified | The `from_graph` callback can supply node widths and heights. Compare alignment, spacing, group constraints and duration against legacy Node Dagre fixtures. Re-layout is explicitly triggered by the user. |
| [AnyDoc 0.2.4 Rust core](https://docs.rs/anydoc/0.2.4/anydoc/) | Upstream 23,842★, pushed 11-18, MIT | In-memory byte interface; building on all three platforms to be verified | Use legacy AnyDoc 0.2.4 results as the baseline, and verify binary Office formats, encrypted or corrupt files, and legacy input and output limits. Keep the original-text bytes and the encoding rules for edits. |
| [cap-std / cap-fs-ext](https://github.com/cap-std/cap-std), [notify](https://github.com/notify-rs/notify), [sha2](https://github.com/RustCrypto/hashes) | 849★ / 12-02 / Apache-2.0 WITH LLVM-exception or Apache-2.0 or MIT. About 3,500★ / released 11-21 / CC0-1.0. About 2,400★ / released 11-30 / MIT or Apache-2.0 | Unix and Windows directory capabilities and watch interfaces; SHA-256 is pure Rust | Adopt the file primitives after passing, on all three platforms, the tests for rejecting symbolic links and reparse points per component, handle-relative publishing, exclusive creation and revision conflicts. Accept the watch by external change hints, and a lost event must be able to trigger a rescan. Saving still verifies the content revision number. |
| [tracing](https://github.com/tokio-rs/tracing), [rusqlite](https://github.com/rusqlite/rusqlite) | 7,110★ / 11-12 / MIT. 4,611★ / 12-03 / MIT | SQLite local storage; verify bindings and the SQLite version when packaging on all three platforms | Verify redaction, queue backpressure and drop statistics, degradation, retention and checkpoints per [logging](../architecture/modules/logging.md). |
| [Rig](https://github.com/0xPlaygrounds/rig), [genai](https://github.com/jeremychone/rust-genai) | 9,388★ / 12-04 / MIT. 960★ / 12-03 / MIT or Apache-2.0 | Rust protocol layer; verify the same TLS and proxy settings on all three platforms | First verify Rig's three protocols, thinking deltas, tool argument fragments, images and usage, then evaluate genai against the same acceptance to fill gaps. |
| [OpenAI Codex `codex-rs`](https://github.com/openai/codex) | 137,499★, pushed 2026-12-07, Apache-2.0. There is no `codex-core` on crates.io, and the workspace version is `0.0.0` | The copied command sandbox covers only macOS (Apple silicon and Intel); other platforms register no command tool | Copy the Seatbelt policy file at a pinned revision; the tool framework, commands and patches, turn loop and multi-agent v2 are written by Openflow, with scope and rules in [agent](../architecture/modules/agent.md#codex-source). Copied files keep the upstream license header, and the crate keeps `LICENSE` and `NOTICE`. |
| [rmcp](https://github.com/modelcontextprotocol/rust-sdk) | 4,192★, pushed 12-03, Apache-2.0 | Rust stdio child processes and Streamable HTTP; both need connection tests on all three platforms | Adopt both official outbound transports uniformly. Native configuration accepts only these two outbound transports. Legacy standalone SSE data is kept with the settings and connectors do not read legacy configuration. |
| [Official A2A Rust SDK](https://a2a-protocol.org/latest/sdk/rust/) | [a2aproject/a2a-rs](https://github.com/a2aproject/a2a-rs) 128★, pushed 12-04, Apache-2.0 | Pure client-side Rust path; testing on all three platforms and against legacy remote teams is pending | Prefer the officially published [`a2a-client-lf`](https://docs.rs/crate/a2a-client-lf/latest), imported in Rust as `a2a_client`, and check the Cargo source. Accept with legacy Agent Card, JSON-RPC, streams, supplementary input, status queries and cancellation. |
| [Wasmtime](https://github.com/bytecodealliance/wasmtime) + WIT | 18,940★, pushed 12-04, Apache-2.0 WITH LLVM-exception | Has [per-platform support tiers](https://docs.wasmtime.dev/stability-tiers.html) | Verify the component model and the chosen architecture on all three platforms. Test shared deadlines, cancellation and authorization between guests and host imports. |
| [ort](https://github.com/pykeio/ort), [whisper-rs](https://codeberg.org/tazz4843/whisper-rs), [DeepFilterNet](https://github.com/Rikorose/DeepFilterNet) | 2,644★ / 12-03 / MIT or Apache-2.0. Codeberg 68★ / released 03-12 / Unlicense. 5,169★ / 11-06 / `deep_filter` is MIT or Apache-2.0 | Depends on native runtimes and backends; CPU and accelerated backends are verified per platform | Keep the legacy model installation and speech processing behavior. Measure `RunOptions::terminate`, the Whisper abort callback, CPU fallback and runtime distribution, and check model and runtime licensing. |
| [FFmpeg / ffprobe](https://ffmpeg.org/legal.html), [ffmpeg-next](https://github.com/zmwangx/rust-ffmpeg), [rsmpeg](https://github.com/larksuite/rsmpeg) | 68,880★ / 12-04 / LGPL or GPL depending on the build. 2,033★ / 11-30 / WTFPL. 878★ / 2025-08-24 / MIT. The bindings also require checking the native library license | Verify the concrete builds, codecs and acceleration capabilities for each of the three platforms separately | In the first stage, use the executables for probing, preview and export. Only measure the benefit and release cost of the bindings if seeking, syncing or multi-node preview misses the baseline targets. |
| [wgpu](https://github.com/gfx-rs/wgpu) | 18,706★, pushed 12-04, MIT or Apache-2.0 | macOS Metal, Windows DX12, Linux Vulkan and others; this project must verify the actual backend it selects | `scene` first establishes a multi-node performance baseline through bounded asynchronous readback. Verify texture handoff, synchronization and resource lifetimes against each window backend, then evaluate zero copy per platform. |
| [Bevy](https://github.com/bevyengine/bevy), [rerecast](https://github.com/janhohenheim/rerecast), [polyanya](https://github.com/vleue/polyanya), [vleue_navigator](https://github.com/vleue/vleue_navigator), [dodgy_2d](https://github.com/andriyDev/dodgy) | 50,199★ / 12-04. 188★ / 11-15. 532★ / 11-09. 507★ / 10-27. 39★ / 03-09. All MIT or Apache-2.0 | Verify Bevy desktop on all three platforms in parallel with the ecosystem versions; navigation and avoidance are Rust implementations | Compare against real scenes on a separate track, and verify glTF, pathfinding, avoidance, separate windows on three platforms, and the save order of scenes and canvases. |
| [cargo-packager / updater](https://github.com/crabnebula-dev/cargo-packager) | 516★, pushed 12-03, MIT or Apache-2.0 | NSIS, DMG, deb, AppImage; verify install and update artifacts per §3.2 | Accept only by tests of installation, upgrade and data retention for platform packages and signed updates. `cargo-packager-updater 0.2.3` was pinned on 2026-12-08 and used only by `app`; local signature fixtures verify the manifest, download, signature rejection and keeping the old version on failure. |
| [interprocess](https://crates.io/crates/interprocess) | Checked 2026-12-08: `2.4.11`, 0BSD OR Apache-2.0, rust-version 1.75 | Unix local sockets, Windows named pipes; same OS user | Used only by `ui` for single instance: per-user endpoint, bounded typed launch requests, first-instance race, receipt confirmation and timeout; no TCP listener. |
| [keyring](https://crates.io/crates/keyring) | Checked 2026-12-08: `4.2.0`, MIT OR Apache-2.0, rust-version 1.88 | macOS Keychain, Windows Credential Manager, Linux Secret Service | Used only by `app` to read and remove legacy keychain entries; new secrets are stored in the local `credentials.json` file with mode 0600 on Unix and atomic replacement, settings store only opaque `apiKeyRef` values, and an unreadable credentials file returns a stable error without falling back to plaintext. Tests use an in-memory stand-in. |
| [rfd](https://github.com/PolyMeilex/rfd) | Checked 2026-12-08: `0.18.0`, ~856★, MIT | Native asynchronous file dialogs on macOS (AppKit), Windows (COM), Linux (XDG Portal / GTK3) | Used by `ui` to implement `Dialogs` (directory, file, save location); verify on all three platforms that an asynchronous dialog does not block the GPUI event loop. |

Each module spec lists its base candidates and their use. For example, `tokio`, `reqwest`, `serde` and `thiserror` are used for the general runtime and data, `cpal`, `symphonia` and `rubato` for audio, `rust-i18n` (lockfile `4.2.4`) for text, `image` (lockfile `0.25.10`) for bitmap decoding and thumbnail scaling, and `chromiumoxide`, `scraper` and `htmd` for connectors. These dependencies are reviewed and pinned together with the corresponding module prototype. `agent`'s calendar scheduling uses `chrono` 0.4 and `chrono-tz` 0.10 to read IANA time zones; daylight-saving skips and rollbacks are accepted with fixed samples per [agent](../architecture/modules/agent.md#automation-scheduling-claiming-and-recovery).

### 3.1 Breaking plugin changes

The official release has no JS runtime, so third-party JS plugins and JS provider scripts all stop working. Decided: plugin UI uses declarative descriptions rendered by the host with GPUI, and plugins do not draw the interface directly. To do:

- Design the description format for declarative UI (component set, state binding, event return) and define it in WIT.
- Migration guide and deprecation schedule.
- Rust / WIT scaffolds corresponding to extScaffold, toolScaffold, nodeScaffold and teamScaffold as deliverables.

Built-in nodes, tools and extensions migrate to Rust, carrying over manifests, configuration, prompts, skills, presets and business data.

### 3.2 Distribution and legacy data directories

| Platform and channel | First install | Update |
|---|---|---|
| Windows | NSIS `.exe` | Signed raw NSIS installer `.exe`, manifest format `nsis` |
| macOS | Signed and notarized `.app` inside a `.dmg` | Signed `.app.tar.gz`, manifest format `app` |
| Linux AppImage | `.AppImage` | Signed raw `.AppImage`, manifest format `appimage` |
| Linux Debian | `.deb` | Installation and upgrades managed by the system package manager |

First install and update support scopes are each governed by build artifacts and end-to-end tests. Manifests are generated per release version and architecture, and updates are applied after signature verification. The update shapes above correspond to the actual install entry points of updater 0.2.3. The Windows and Linux entry points write the verified payload directly, and the macOS entry point unpacks gzip/tar. Re-check artifacts and signature formats when changing the updater version. [cargo-packager](https://docs.rs/crate/cargo-packager/latest/source/README.md) · [cargo-packager-updater 0.2.3](https://docs.rs/crate/cargo-packager-updater/0.2.3)

`workspace` handles writes through the opened data root. The default directory is the target default path in the table below; an explicit `--data-dir` accepts only an absolute path and takes precedence; development builds that need the repository `data/` pass it explicitly. It does not automatically detect, copy or migrate `data/` next to a legacy installation: existing files stay as they are, users can explicitly specify the data root and open projects, and "About" shows the actual result of `StoragePaths`.

| Platform | Target default path | Legacy path (compatibility reference only, not auto-detected) |
|---|---|---|
| Windows | `%LOCALAPPDATA%/Openflow/data` | `data/` under the installation root. `apps/desktop/installer/installer.nsi` records `openflowInstallDirectory` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\local.openflow.desktop.stable`, plus the `[application]` section of `openflow.ini`; the default installation root is `%LOCALAPPDATA%/local.openflow.desktop/stable`. |
| macOS | `~/Library/Application Support/Openflow` | `data/` next to the legacy `.app`. Based on `installDirectory` / `dataDirectory` in `apps/desktop/src/index.ts` and the `/Applications` installation location in `apps/desktop/scripts/packageMacPkg.ts`. |
| Linux | `${XDG_DATA_HOME:-$HOME/.local/share}/openflow/data` | The same as the target path above. `apps/desktop/src/linuxLauncher.ts` accepts an absolute `XDG_DATA_HOME` that is not the root directory. |

Updates, uninstallation, signature failures and aborted updates must all verify data retention. Project directories in the project list are independent of the application data root and continue to open at their own paths.

### 3.3 Reference projects for in-house controls

`node-graph`, `rich-text` and the video player are in-house. Comparable open-source implementations in the GPUI ecosystem have few stars and inactive maintenance, and most pin a GPUI source different from GPUI Kit, so they are not used as dependencies. The projects in the table below are implementation references only; the data is GitHub repository information from 2026-12-07, rechecked with `gh api repos/<repository>`.

Openflow is licensed under Apache-2.0. Reference rules:

- Public documentation and behavior of any project may be read.
- When copying MIT or Apache-2.0 code, keep the original copyright and license notice in the file header; for Apache-2.0 also keep the NOTICE content.
- An unmodified MPL-2.0 crate may be used as a crates.io dependency and must be listed in the third-party notices. Do not modify MPL-2.0 files or copy MPL-2.0 code into Openflow files.
- Do not copy code from GPL, AGPL or unlicensed projects. Zed's interface and editor crates (`editor`, `markdown`, `markdown_preview`, `image_viewer`, `keymap_editor`, `agent_ui`, `ui` and others) are GPL-3.0-or-later and depend on Zed's own `workspace`, `project`, `settings` and a git version of `gpui`, which is not the same package as the `gpui-pre` that GPUI Kit uses, so they are not reused. Only low-level crates such as `gpui`, `sum_tree`, `collections`, `util` and `gpui_macros` are Apache-2.0 in Zed, and GPUI Kit already covers the parts needed.

| Control | Reference project | Stars, license, GPUI source | What may be referenced |
|---|---|---|---|
| `node-graph` | [tu6ge/ferrum-flow](https://github.com/tu6ge/ferrum-flow) | 98★, Apache-2.0, `gpui 0.2.2`, last pushed 2026-06-07 | Plugin-style interaction, viewport and edge drawing |
| `node-graph` | [pacifio/gpui-flow](https://github.com/pacifio/gpui-flow) | 57★, MIT, Zed git `gpui`, last pushed 2026-03-23 | React Flow-like node rendering, snapping and marquee drag, fit view |
| `node-graph` | [JetSquirrel/gpui-graph](https://github.com/JetSquirrel/gpui-graph) | 5★, Apache-2.0, `gpui-base 0.12.0` (same source as GPUI Kit) | Drawing and input wiring on the same GPUI version |
| `rich-text` | [wabzqem/gpui-kit-markdown-editor](https://github.com/wabzqem/gpui-kit-markdown-editor) | 25★, Apache-2.0 (`Cargo.toml`), editor host interface based on GPUI Kit | Block editing, cross-block selection, input methods, input rules and undo |
| `rich-text` | [mattrbdr/gpui-editor-ui](https://github.com/mattrbdr/gpui-editor-ui) | 1★, MIT, core crate does not depend on GPUI | Block document model for lossless ProseMirror/Tiptap JSON round trips, slash and mention menus |
| Video player | [cijiugechu/gpui-video-player](https://github.com/cijiugechu/gpui-video-player) | 104★, MIT, GStreamer, `gpui-pre =0.3.9` | Frame upload as textures, YUV conversion, playback state and controls |
| Video player | [karyalabs/gpui-av](https://github.com/karyalabs/gpui-av) | 0★, MIT, experimental | Platform-native decoder integration |

The video player does not introduce GStreamer: decoding and audio/video synchronization are handled by [media](../architecture/modules/media.md#playback), and `ui` only presents frames and controls, see the [ui component mapping](../architecture/modules/ui.md#component-mapping).

## 4. Data compatibility and performance acceptance

The [semantic project cutover](../architecture/modules/project-model.md#ai-migration-of-legacy-projects) rejects opening a legacy project and legacy canvas in place. The application ships a Markdown migration guide, and the Agent writes migratable content into the new project while viewing the legacy project read-only. Verify retained behavior against the legacy workflow; global installation and settings keep their own acceptance.

The following are acceptance items. First fix the input with `master` behavior and sanitized historical samples, then record the test commands, platform, input size, metrics and results.

| Acceptance | Sample and operation | Result to verify |
|---|---|---|
| New project format and global data | With legacy project samples, test rejection of opening and migration replay; with new project samples, test open, edit, restore and export. Global settings use their historical samples. | Both rejection of opening and migration write nothing to the legacy project; new project media references are valid and semantic diagnostics are clean; global settings are accepted under the corresponding compatibility rules. |
| Write safety and undo | Concurrent saves, external modification, cross-project paste, deleting the last canvas, interrupted publishing, Unix symbolic links and Windows reparse points. | A complete file is published atomically. A stale revision cannot overwrite newer content. Project undo reverses a committed user gesture or Agent turn. Operations preserve the last valid canvas. |
| Task and subscription recovery | Session fixtures with scripted model streams and a local fake provider, simulating subscription lag, re-subscribing while awaiting approval, quitting, and a crash after automation claim. | Re-fetchable snapshots, approvals and terminal states are preserved. Verify streaming tool fragments, cancellation, branching, compaction and recovery, with no duplicate claims or dispatch. |
| Duplicate paid submission | A fake provider accepts the request and then times out, returns 5xx, or the application fails to write the checkpoint or restarts. | Shows the result as unknown, prefers recovering the remote ID and verified artifacts, and keeps the submission count at one when there is no idempotency support. |
| Three-platform build and IME | On each platform, run the GPUI prototype and `cargo tree` with the target toolchain, type Chinese pinyin and edit complex tables for real. | Dependency sources are consistent, windows work, composition input and undo are reliable, and legacy document structures are preserved. |
| GPU and media performance | On the same device and the legacy baseline, run 2k/5k nodes, continuous preview, seeking and long-stream input. Unit-test GPU readback, composition and multi-node stress. | Report frame time, input response, resource limits, audio/video error and image quality, and choose the path per the §1.2 baselines. |
| Install and upgrade | Install and upgrade from copies of the legacy data directory on each platform, simulating unsigned/corrupt packages, package installation failure, old and new directories coexisting, and uninstallation. | Each install and update format is routed correctly, sources are verifiable, and existing projects and both data copies are preserved. |

## 5. Implementation order and switchover conditions

### Phase 0: Technical validation (3–4 weeks, including abandonment conditions)

Validate `logging` and `types` first, delivering `logging` first. Other candidates independently collect prototype evidence per the conditions for use in §3; before a module contract depends on a candidate, re-check that candidate's results.

- Validate the GPUI window, menus, Chinese input methods, high DPI and dependency sources on all three platforms separately.
- Measure controlled canvas interaction and hit testing with 2k/5k nodes on the same device. Document prototypes verify AnyDoc limits, editor input methods and complex tables.
- Measure media seeking, synchronization and multiple previews. For 3D, establish a bounded asynchronous readback baseline and evaluate texture transfer per platform. Verify Bevy's track E separately.
- Verify opening directory capabilities and atomic publishing, and replay outbound protocols, paid submission recovery and local inference cancellation.

When a prototype fails, record the gap and measurement results. Fix the module's contract only after the corresponding compatibility, licensing, platform or performance thresholds are met.

### Phase 1: First native path

Establish the Rust workspace on a separate branch and complete "open legacy project → edit canvas → undo → save → reopen". This path calls in-process Rust modules directly and verifies legacy formats and save safety. Large-graph interaction is accepted with the GPUI prototype. The first tasks are in the [workspace task sheet](tasks/workspace.md) and the [canvas task sheet](tasks/canvas.md). After both are independently verified, `app` connects directory entry identity, disk revision numbers and canvas edit revision numbers.

### Phase 2: Parallel tracks

First fix the `providers` text request and stream event contracts. Once the contracts are fixed, `providers`' text protocols, media generation and recovery can proceed in parallel with `agent`'s session, team, automation and tool implementation. `agent` is independently accepted through scripted model streams; after both modules pass their complete acceptance matrices, `app` runs the headless path with the real modules, sanitized data and a local fake provider. The implementation order is in the [task index](tasks/README.md#providers-and-agent).

The GPUI product interface starts after both modules and `app`'s headless path pass acceptance; `theme`, `node-graph` and `rich-text` under `library/` do not depend on business modules and are not subject to this limit, so they can be implemented earlier, see the [task index](tasks/README.md#library-shared-packages). External connectors, media processing and the plugin host are each delivered on this track, and each module's port acceptance for these capabilities uses fake implementations.

| Track | Content |
|---|---|
| A Core | Providers, workspace, canvas, projects and settings, the GPUI shell and installation capabilities. |
| B agent | Write the turn loop, tool framework, command and patch tools, macOS sandbox and subagents; the Seatbelt policy comes from Codex, and session recording logs, teams and automation are in-house. Accept with scripted model streams and "long thinking stream → tool modifies the current canvas → cancel or undo". |
| C Media and local models | Media nodes, recording and playback, export, local inference. After each path is migrated, remove its dependency on the legacy runtime. |
| D Document editor | Deliver the in-house GPUI rich-text editor, accepting Chinese input methods, tables, task lists and legacy data round trips. |
| E Previz | Independently validate the Bevy editor and its assembly with the desktop application. Whether the mainline switchover may ship without it must be stated when the project starts. |

Each track has its own acceptance and switchover conditions, and the legacy version is kept as the reference for data formats and behavior.

### Phase 3: Switch to the official release

After the native version passes feature compatibility, performance and platform acceptance, switch the default build. The official installer contains only the native desktop runtime and the tools needed for retained features (such as FFmpeg). Keep the legacy tag for rollback and legacy project comparison.

## 6. Prerequisites and risks

- **Rust conventions are in AGENTS.md**: naming follows Rust conventions (`snake_case` / `UpperCamelCase`), and the `rust` branch allows and requires new tests. Required tests cover semantic project and canvas round trips, read-only legacy refusal and AI migration replay, supported settings round trips, Agent behavior, write safety and project undo.
- **Main risks**: version consistency between GPUI snapshots and Kit and assistive technology support, texture handoff across GPU backends, legacy format compatibility for rich text and Previz, the closure scope of Codex copies, and automation recovery.
