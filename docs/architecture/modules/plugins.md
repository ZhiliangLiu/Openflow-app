# `plugins`

> Priority: P3　Owner agent: unassigned　Type: business crate　Location: `crates/plugins/`

## Responsibilities

The plugin system's **host and data structures**. Plugins are **WebAssembly components (Wasmtime + WIT)**, the interface is a **declarative description** rendered by the host with GPUI, and the runtime contains no JavaScript.

- **Plugin packages and manifests**: package format, metadata, version (SemVer), install and upgrade rules, permission declarations.
- **Host**: load components with Wasmtime, instance management, resource limits (memory, time, fuel), cancellation.
- **WIT interfaces**: the four plugin worlds of nodes, tools, document extensions and provider adapters; the capabilities the host provides to plugins (logging, HTTP, constrained files, configuration, time).
- **Permissions**: declared in the manifest and granted by the user; no permissions by default.
- **Declarative UI descriptions**: component sets, state bindings, and the data structures for events going back (rendered in `ui`).
- **Content plugins**: skills (`SKILL.md` plus resources) and teams (`team.json`) contain no code and keep the old formats.
- **Configuration and menus**: per-plugin configuration storage (through `app`), and normalization of node menus.

## master reference

Paths are relative to the repository root; view them with `git show master:<path>`.

| Path | Content | Keep | Discard |
|---|---|---|---|
| `apps/server/src/utils/plugins/install.ts` (`skillZip`, `skillArchive`, `installSkill`) | Installation: nodes (`.umd.js` with the header comment `/*! openflowNode:{...} */` containing `version`, must export `openflowNodes.<name>`), document extensions, tools, skills (Markdown, ZIP, TAR / TAR.GZ); SemVer comparison (`requireNewerVersion`); install time `pluginInstalledAt` (the last successful install including updates); `skillZip`: supports only stored and Deflate entries, validates the directory and declared sizes before bounded decompression, never extracts the archive directly to disk, and rejects complex PAX/GNU extensions; `force` overwrite and market version `marketVersion` | version rules, install records, **all security rules of skill ZIPs** (skill and team formats are unchanged); the validation idea that file names match export names | static checks of `.umd.js` and JS source, Bun module cache handling |
| `apps/server/src/utils/conf/index.ts` | Top-level settings types for `conf` | JSON hierarchy of plugin configuration, install time and the disabled-skill list | the JS config library |
| `apps/server/src/utils/plugins/initialize.ts`, `apps/server/src/utils/plugins/initializeExt.ts` | Sync built-in plugins into the data directory: version sync overwrites only matching built-in single files, and `rename` within the same directory preserves the old file on failure | sync semantics (upgrade built-ins, leave user plugins alone) | JS files |
| `.../plugins/nodes.ts`, `tools.ts`, `ext.ts`, `modelContext.ts`, `development.ts` | List installed plugins, enable and disable, configuration cleanup (`cleanNodeMenuSettings`: scan only installed file names; keep configuration for disabled nodes; disable only once for old pre-upgrade installs), model context, plugin development assistant | enablement state and configuration retention rules | development assistant (the `pluginDeveloper` tool is a separate question) |
| `apps/server/src/lib/nodeMenu.ts` | Node menu: `NodeMenuItem`, `StoredNodeMenuItem` (a string, or `{type, alias?, hidden?}`, or a group); `normalizeNodeMenu` (old configurations deeper than three levels promote children and keep hidden state), `resolveNodeMenu`, `filterNodeMenu`, `serializeNodeMenu` | all normalization rules (old configurations must stay readable) | none |
| `packages/nodeScaffold/`, `nodeShared/`, `toolScaffold/`, `extScaffold/`, `teamScaffold/` (readme) | Scaffold conventions: node skeleton (title bar, content card, connection points), fixed output structure, input reading, events, plugin localization (`i18n/*.json` inside the plugin directory merged into the artifact), shared Markdown editing dependencies | **plugin capability inventory**: node input/output ports, output types, events (input, output, delete, connection validation), file capabilities, business reuse in `nodeShared` such as generation and history; the parameter schema of tool plugins and the "本地模型" (local model) capability; the extension component contexts (text binding, save, search, link opening) | Vue components, Vite builds |
| `packages/pluginServer/src/`, `apps/server/src/utils/pluginServer/`, `routes/pluginServer/`, and the "HTTP and WebSocket service" section of `packages/extScaffold/readme.md` | Plugin background service: HTTP and WebSocket routes, 30-second handshake, 8 MB whole-message limit, in-process leases | the capability requirement (plugins need background logic and bidirectional messages) → replaced by WIT exported functions and host events | **HTTP and WebSocket themselves** (no listening ports) |
| `packages/tools/*` (`askUser`, `assetOperator`, `browser`, `canvas`, `ffmpeg`, `pluginDeveloper`, `sandbox`, `skillOperator`, `webFetch`, `webSearch`, `workspace`) | **Built-in tools**: names, parameter schemas, execution modes | these become built-in Rust tools (registered by `app` with `agent`) rather than plugins; keep the "third-party tool plugin" interface | `sandbox` (a JS sandbox with no counterpart; command execution is provided by `agent`'s `exec_command` inside the macOS sandbox and is not a plugin capability) |
| `packages/ext/*` (`canvasNode`, `image`, `md`, `media`, `txt`) | Built-in file extensions: suffix associations, metadata (`id`, `displayName`, `icon`, `extensions`, `resourceKind`, `text`) | suffix associations and metadata (the association table in `settings`) | built-in extensions become built-in `ui` views, and third-party extensions use declarative UI |
| `apps/server/src/routes/plugins/`, `nodes/`, `tools/`, `ext/` | List, install, enable, configure, uninstall | business behavior: confirmation before install (`pluginInstallConfirmation.ts` is in the frontend) | route shells |
| `packages/skills/canvas/SKILL.md`, `packages/teams/storyboardTeam/team.json` | Skill and team content | reuse as-is | none |

## Boundaries (what this module does not do)

- **Does not render interfaces**: the declarative description defines data structures in this module and is rendered in `ui`; the visualization inside nodes (how a node looks on the canvas) is drawn by `ui` from the description.
- **Does not run JavaScript**: old `.umd.js` nodes, `.js` tools and extensions are incompatible, and the only option is to prompt for migration.
- **Does not listen on the network**: plugin background logic is a Wasm exported function.
- **Does not write files**: plugin package installation is written by `app` through `workspace`; this module validates and loads.
- **Does not decide built-in tools**: built-in tools are registered by `app`, not part of the plugin mechanism.
- **Does not depend on other business crates**.

## Allowed dependencies

Internal: `types`, `logging`. Third-party:

| Purpose | Choice | Notes |
|---|---|---|
| Wasm runtime | `wasmtime` (component model) | fuel, memory and timeout limits |
| Interfaces | WIT + `wit-bindgen` (plugin side), `wasmtime::component::bindgen!` (host side) | the Zed extension system is the reference |
| Serialization | `serde`, `serde_json`, `toml` (manifests) | |
| Version | `semver` | the old comparison rules |
| Compression | `zip` | skill packages and plugin packages |
| Verification | `sha2` | integrity |

## Design

### Plugin worlds

Four WIT worlds, each with explicit exports and imports:

| World | Exports (implemented by the plugin) | Imports (provided by the host) |
|---|---|---|
| `node` | port declarations, `render` (returns a declarative UI tree), `on-event` (event callback), `run` (compute outputs) | logging, configuration, constrained files, time, HTTP (per permission) |
| `tool` | tool list and parameter schemas, `execute` | as above, plus the agent context (read-only) |
| `ext` | suffix and metadata, `render`, `on-event`, text binding | as above, plus read/write of the current document text |
| `provider` | see `MediaProviderPlugin` in `providers` | logging, HTTP (constrained), configuration |

### Declarative UI descriptions

`plugins` defines an immutable tree; `app` hands the validated tree to `ui`, which diffs and renders it.

- **Component set** (first batch): containers (row, column, grid, divider), text, heading, image, button, input (single-line, multi-line, number, slider, switch, dropdown), list, table, progress, label, card, placeholder hint. Every component has a stable `id`, style tokens (spacing, alignment, accent color name; arbitrary pixels and colors are not accepted) and an accessibility label.
- **State bindings**: component values come from state keys held by the plugin or from read-only context provided by the host; user input produces `event { id, kind, value }` passed back to `on-event`, and the plugin returns a new tree or a patch.
- **Constraints**: the node count, depth and text length of the tree are bounded; resources (images) may reference only paths inside the plugin package or authorized workspace paths.
- New components are added through WIT version upgrades, and old plugins keep working.

### Permissions

Manifests declare required permissions: `network` (domain allowlist), `workspace-read`, `workspace-write` (restricted to a subdirectory), `clipboard`, `notification`. The user confirms at install time, and execution follows the declaration at runtime; undeclared calls return an error. There are no permissions by default.

### Resource limits

Instances limit memory, fuel and concurrency. When a call is enqueued, record the absolute deadline on the monotonic clock; queuing, guest execution and every host import share the remaining time. Guest execution is interrupted by fuel and epoch checks. Host imports must be cancellable asynchronous operations; `HostServices` receives the same cancellation token and deadline, and sub-operation timeouts equal at most the remaining budget. Capabilities that block and cannot be released within the deadline must not be exposed as host imports.

When the deadline expires or a cancellation arrives, stop new work and return the corresponding error. After cancellation, stop waiting for in-flight external side effects that cannot be rolled back, forbid automatic replay, and finish already-started atomic publications according to `workspace`'s commit boundary and verify the result. Release or rebuild the interrupted instance, then accept subsequent calls. Wasmtime's epoch and fuel only handle guest execution. [Wasmtime Config](https://docs.wasmtime.dev/api/wasmtime/struct.Config.html#method.epoch_interruption)

### Handling old plugins

Old `.umd.js` nodes and JS tools and extensions are not loaded; the install list shows them as "不兼容" (incompatible) with migration notes and a deprecation timeline (see open questions). Skills and teams work as-is.

## Contracts

WIT files live in `crates/plugins/wit/` and are versioned.

### Public interface

```rust
pub struct PluginHost { }
impl PluginHost {
    pub fn new(config: HostConfig) -> Result<Self, PluginError>;
    pub fn inspect(&self, package: &[u8]) -> Result<PluginManifest, PluginError>;
    pub fn load(&self, package: Vec<u8>, grants: PermissionGrants) -> Result<PluginHandle, PluginError>;
    pub fn unload(&self, id: &PluginId);
    pub fn list(&self) -> Vec<PluginSummary>;
}

pub struct PluginHandle { }
impl PluginHandle {
    pub fn manifest(&self) -> &PluginManifest;
    pub async fn render(&self, request: RenderRequest, cancel: CancellationToken) -> Result<UiTree, PluginError>;
    pub async fn handle_event(&self, event: UiEvent, cancel: CancellationToken) -> Result<UiUpdate, PluginError>;
    pub async fn run(&self, input: PluginInput, cancel: CancellationToken) -> Result<PluginOutput, PluginError>;
    pub async fn call_tool(&self, name: &str, arguments: serde_json::Value, cancel: CancellationToken) -> Result<serde_json::Value, PluginError>;
}

pub struct PluginManifest {
    pub id: PluginId,
    pub name: String,
    pub version: semver::Version,
    pub kind: PluginKind,
    pub permissions: Vec<Permission>,
    pub extra: serde_json::Map<String, serde_json::Value>,
}

pub enum PluginKind { Node, Tool, Extension, Provider, Skill, Team }

pub struct UiTree { }
pub struct UiEvent { pub component: ComponentId, pub kind: UiEventKind, pub value: serde_json::Value }
pub struct UiUpdate { pub tree: Option<UiTree>, pub state: Option<serde_json::Value> }

pub fn normalize_node_menu(value: &serde_json::Value) -> Vec<NodeMenuItem>;
pub fn resolve_node_menu(saved: &[NodeMenuItem], nodes: &[NodeSummary]) -> Vec<NodeMenuItem>;
pub fn serialize_node_menu(items: &[NodeMenuItem], installed: Option<&HashSet<String>>) -> Vec<StoredNodeMenuItem>;

pub fn require_newer_version(current: &str, incoming: &str) -> Result<(), PluginError>;
pub fn read_skill_package(file_name: &str, bytes: &[u8], limits: ArchiveLimits) -> Result<SkillPackage, PluginError>;
```

`UiTree`, `UiEvent` and `UiUpdate` are defined by this module and kept in sync with WIT. See `wit/` for the fields. Types used by the interface are re-exported through [app](app.md).

### Required ports

| Port | Implemented by | Purpose |
|---|---|---|
| `HostServices` (HTTP, constrained files, configuration, clipboard, notification) | `app` (files through `workspace`, HTTP through `WebClient::request` from [connectors](connectors.md)) | host capabilities imported by plugins; every call checks permissions first, receives an absolute deadline and a cancellation token, and propagates timeouts and cancellation downward. HTTP may reach only hosts declared by the manifest's `network` permission, targets must resolve to public addresses, and the host provides no other HTTP egress |
| `PluginStorage` | `app` (through `workspace`) | save and read installed plugin packages and per-plugin configuration |

### Events and errors

`PluginError` (stable codes): `plugins.invalid_package`, `plugins.incompatible_version` (host and WIT versions disagree), `plugins.not_newer` (an upgrade must be newer), `plugins.permission_denied`, `plugins.resource_limit`, `plugins.trap` (plugin crashed, includes the plugin ID but not internal addresses), `plugins.timeout`, `plugins.cancelled`, `plugins.legacy_unsupported` (old JS plugin).

### Data format

- **Plugin package**: `.ofplugin` (ZIP: `plugin.toml` manifest, `plugin.wasm` component, optional `i18n/*.json`, resources); the final naming is open.
- **Skill package**: identified by file name as a single Markdown file (installed as `SKILL.md`), ZIP, TAR, TAR.GZ or TGZ. Files and extracted contents are each limited to 20 MiB, and archives to at most 2000 entries. Exactly one `SKILL.md`, with all resources inside its directory, and installed resources are regular files. ZIP supports only stored and Deflate entries and rejects ZIP64 and multi-volume archives. TAR rejects complex PAX/GNU extensions. Path, duplicate-name, entry-length and checksum validation is kept, and links and special files are rejected.
- **Team**: `team.json` plus member Markdown and a knowledge base.
- **Settings**: the root of `settings.json` keeps `nodeConfigs`, `toolConfigs`, `extConfigs`, `pluginInstalledAt`, `disabledSkills` and unknown fields. The node menu lives separately under `settings.general.nodeMenu`.
- **Old settings and skill packages**: generate redacted settings copies from `master`; after plugin configuration edits, the root keys and unknown fields remain in their original positions. Import single Markdown, ZIP, TAR and TAR.GZ separately, validating resources against the old limits.
- **Node menu**: `StoredNodeMenuItem` is kept.

### Concurrency and threading

Each plugin instance runs on a dedicated thread or thread-pool task; calls are `async` and do not block the calling thread; `PluginHandle` is cloneable, and calls on the same instance are serialized.

### Stability

WIT is versioned by package version, and the host supports the current and previous major versions at the same time; new components and capabilities are new exports or optional fields.

## Requirements for other modules

- `ui` renders the `UiTree` delivered by `app`, maps style tokens to the theme, and hands `UiEvent` to `app`.
- `app` requests the initial tree through `PluginHandle`, forwards user events and delivers `UiUpdate`.
- `app` shows permissions and asks for confirmation before installation; registers plugin tools with `agent` and plugin providers with `providers`.
- Logging: plugin ID, version, call name, duration, fuel usage; do not log argument or return values.

## Acceptance and testing

Acceptance items below. Run `cargo test -p plugins` against test plugins built in the repository (`tests/fixtures/` holds precompiled small `wasm` files, and the build script lives there too):

- **Manifests and packages**: valid and invalid packages; version comparison and `not_newer`; every skill ZIP security case ported item by item from master (path traversal, symbolic links, limits exceeded, complex TAR/ZIP headers).
- **Loading and calls**: one plugin each for the node, tool, extension and provider worlds; render, events, run, tool calls.
- **Permissions**: undeclared network and file calls are rejected; declared but ungranted calls are rejected; out-of-bounds paths are rejected.
- **Resource limits**: infinite loops (fuel exhaustion), memory bloat, timeouts, concurrency limits; exceeding a limit terminates only that instance and the host keeps running.
- **Cancellation and timeouts**: cover cancellation while queued, interruption of a Wasm loop, and unresponsive fake HTTP / file host imports. When the shared deadline arrives, the call returns `timeout`, user cancellation returns `cancelled`, later calls still work, and already-started side effects are not replayed.
- **Declarative UI**: tree size and depth limits; invalid components rejected; event round trips; patch application.
- **Node menu**: `normalizeNodeMenu` and the others use real old configuration samples from master and match the old output (promotion beyond three levels, hidden state).
- **Old plugins**: `.umd.js` is reported as `legacy_unsupported` and not executed.
- **Logging**: no plugin arguments or return content reaches `info` or above.

## Open questions

- **Plugin package format and naming** (owner-only decision): `.ofplugin`, WIT package names, versioning policy.
- **The first component set and expressiveness of declarative UI**: the internal interfaces of old nodes (image, video, audio, generation nodes) are complex and some cannot be described declaratively; it must be decided which become built-in nodes (implemented by `ui`) and which allow third-party plugins. The recommendation is to make all current built-in nodes built-in, and to support only "tools" and "providers" for third-party plugins initially, opening nodes and extensions once declarative UI matures.
- **Migration guide and deprecation timeline**: handling of old JS plugins; whether the market (`marketVersion`) continues.
- **Reference design for WIT**: compare the WIT and permission design of the Zed extension system, and verify Wasmtime component model startup time and memory in phase 0.
- **Plugin background services**: an inventory of the old `pluginServer` use cases, confirming whether all can be replaced by exported functions plus host events.
