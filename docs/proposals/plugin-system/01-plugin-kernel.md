# Sprint A: Plugin Kernel

This sprint delivers local installation, execution, grants, settings pages, node actions, and node status, while freezing the media provider ABI. The kernel lives in `crates/plugins`; business adapters live in `app`, and `plugins` depends only on `types`, `logging`, and foundational libraries. The [plugin worlds module contract](../../architecture/modules/plugins.md#plugin-worlds) records the three-world design. Per the [decided scope](README.md#decided), custom node types, document extensions, third-party Agent tools, and background services will be introduced later via new worlds; built-in nodes, tools, and file associations continue through existing entry points.

## Package, Permissions, and Storage

- An `.ofplugin` package is a ZIP archive containing exactly one root `plugin.toml` and one raw Component Model `plugin.wasm`, plus optional `i18n/<locale>.json` and `assets/` entries. Cap the archive size, each entry, and cumulative uncompressed size at 20 MiB and 2,000 entries, accepting only Stored and Deflate compression. Verify central-directory and local-header consistency, non-overlapping byte ranges, lengths, and CRCs. Reject ZIP64, multi-volume archives, encryption, symlinks and special files, absolute paths, drive letters, backslashes, empty or dot segments, reserved device names, case-insensitive or normalization collisions, and file/directory prefix conflicts. Re-enforce per-entry and cumulative byte caps during actual reads. Read assets by canonical path from the verified package, and store the package as raw bytes.
- Set `schema_version = 1`. `id` is a 3–96 character lowercase ASCII dotted identifier with at least two segments, each starting with a letter and allowing letters, digits, and interior hyphens. `version` is SemVer; upgrades strictly compare precedence, and build-metadata-only changes are not upgrades. `world` names a WIT world, `wit_version` records the SDK interface version, and `name` is the package display name. `[permissions]` declares `network_origins`, `node_read`, `node_status`, `node_output`, `browser_control_origins`, `browser_external_origins`, `browser_signin_origins`, `browser_attach`, and `browser_capture`. Permissions default to empty; HTTPS origins match strictly on canonicalized scheme, IDNA host, and port (V1 accepts public DNS names and default ports only); boolean permissions default to `false`.
- `[contributions]` declares `settings_page`, `[[contributions.node_actions]]` with unique `id`, `label_key`, and `node_types` (`image`, `video`, `audio`), and `[[contributions.media_providers]]` with unique `id`. `[config.fields.<key>]` declares local plain configuration using `type` (`string`, `boolean`, `integer`) plus optional `default` and `required`, capping strings at 4 KiB and config objects at 64 KiB; reject unknown keys and type mismatches on write. Derive capabilities from the declared world and contributions, reporting `plugins.capability_unavailable` when the runtime environment lacks them. Compute settings availability independently from current project/node action availability. Verify imported and exported instance types, declared world, and interface version, rejecting unknown imports, unknown permissions, and mismatched contributions. Gate every host call on the intersection of live manifest declarations, user grants, and call purpose, rejecting violations with `plugins.permission_denied`. Prompts for node menu, compiled content, output import, and browser grants must state where data is sent; invoking a node action grants access only to that specific node for that invocation.
- Users manually select a local package; install confirmation binds to the verified bytes' SHA-256 digest, ID, version, and canonical permission list. Read the selected file once: `AppHandle` issues a single-use, time-bounded pending confirmation ticket, and submission consumes that exact snapshot. Any digest change for an installed ID requires re-confirmation, even if the permission list is unchanged. Package signing is deferred until remote distribution is introduced. Serialize install, enable, revocation, upgrade, and uninstall per plugin ID, verifying on-disk state via revision CAS and publishing a new generation only after durable persistence succeeds. Upgrades validate the candidate ABI first, deactivate the old generation, and commit the new active pointer only after candidate activation succeeds; on failure, restore the previous grants, config pointer, and runtime state while invalidating old-generation calls and leases. Activation may only read config and describe contributions with no external side effects. On crash recovery, the atomic registry index pointer defines the authoritative active version.

| Data | Persistence Owner and Location |
| --- | --- |
| Installed packages | Written by `app` via the data-directory `Workspace` to `plugins/packages/<id>/<digest>.ofplugin` using exclusive create. Keep compilation caches in memory keyed by digest and engine version; never deserialize native code from packages |
| Install registry and grants | `plugins/registry.json`, storing schema version, active digest, version, enabled flag, approved canonical permissions, and install timestamp. Restrict access to the current user; atomic overwrite |
| Plain plugin config | `plugins/config/<id>/<digest>.json`, read-only to the host-validated config at enable time, validated against the package field declarations and written via `expected-revision`. Upgrades build a candidate config from compatible matching fields so failures can roll back to the previous version |
| Plugin credentials | Held by `crates/app/src/credentials.rs::SystemCredentialStore`, keyed by plugin ID, approved purpose, and instance. Settings store only host-created references populated via native secret inputs; guest configs and UI trees never return secrets. Sprint A has no arbitrary secret import; Sprint B injects credentials on the host during authenticated requests. Failed updates retain the old reference; secret rotation stages the new key before switching the reference |
| Project data and ephemeral resources | Business data remains owned by the semantic project and `workspace`. Browser profiles, downloads, and upload staging directories are defined in [Sprint C](03-google-flow-bridge.md#process-and-directories) |

The manifest below enables only a settings page. The plugin must still export every interface required by its world; undeclared node actions are rejected by the host at dispatch time.

```toml
schema_version = 1
id = "example.preferences"
name = "Example Preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"

[contributions]
settings_page = true

[config.fields.compact]
type = "boolean"
default = false
```

Deactivation or revocation closes admission and invalidates call grants and handles first, then cleans up UI, queues, and external resources. Uninstalling removes registration and grants while retaining plain config, browser profiles, published project assets, and credentials; optional local deletion requires separate explicit confirmation. Retained config re-binds only after reinstall with explicit user confirmation, and prior permissions must be re-approved. Unreferenced candidate packages and app-created temporary files are reclaimed from known owner directories via `workspace`. All file writes follow the [workspace atomic-write and deletion contract](../../architecture/modules/workspace.md#atomic-writes).

Inventory legacy `nodes/*.umd.js`, `tools/*.tool.js`, `ext/*.ext.js`, and `ext/ext-*.umd.js` read-only from the explicit data root by name, type, enabled map, and install time, honoring `.disabled` markers without modifying source files. Verify exact directories against `master:apps/server/src/utils/plugins/{nodes,tools,ext}.ts`, skip symlinks, directories, and unreadable entries, and surface `plugins.legacy_unsupported` with a migration entry point. Preserve unknown nodes and attributes within supported project formats while hiding legacy JS types from executable menus. Keep `nodeConfigs`, `toolConfigs`, `extConfigs`, `pluginInstalledAt`, `disabledSkills`, `settings.general.nodeMenu`, and unknown fields in place as raw data; node menu normalization remains with the legacy project migration. Skill and team package installation stays with the Agent skill and team catalogs, and the plugin kernel does not parse those archives; Teams retain `team.json`, member Markdown, and knowledge bases consumed via the [Agent Skill/Team catalog](../../architecture/modules/agent.md#teams-and-subagents), and legacy JS tools referenced by Teams display as unavailable. Updating built-in bundled content touches only host-owned built-in copies.

## WIT 1.0.0

Save the complete definition below to `crates/plugins/wit/plugin.wit`. Every export listed in a WIT world is mandatory; the manifest controls only visibility and grants for contributions within that world. Each package declares one world. Settings, node actions, media providers, and browser capabilities share interfaces via concrete composite worlds. The host generates per-world bindings and type-checks components before linking. Additive interfaces or composite worlds are permitted within the same major version; existing interface signatures, enums, and record fields are frozen. Breaking releases support the current and previous major versions side by side using separate bindings. Sprint A implements runtimes and ABI fixtures for `interactive-plugin` and `media-provider-plugin`; Sprint B wires business adapters. `browser-plugin` defines Sprint C's generic interface and has no activatable host implementation until Sprint C clears its validation gate; if Sprint C adjusts boundaries, it publishes a separate new interface and world without changing Sprint A/B worlds.

```wit
package openflow:plugin@1.0.0;

interface types {
  record failure {
    code: string,
    detail-key: option<string>,
  }

  record config {
    revision: string,
    json: string,
  }

  record node-lease {
    token: string,
  }

  record media-handle {
    token: string,
  }

  record tab-lease {
    token: string,
  }

  record capture-lease {
    token: string,
  }

  record download-handle {
    token: string,
  }

  enum media-type {
    image,
    video,
    audio,
  }

  record reference {
    role: string,
    media: media-handle,
    media-type: media-type,
  }

  record action-input {
    node: node-lease,
    media-type: media-type,
  }

  record node-input {
    prompt: string,
    references: list<reference>,
  }

  record download-ready {
    capture: capture-lease,
    download: download-handle,
    media-type: media-type,
    size-bytes: u64,
  }

  variant host-event {
    node-cancelled(node-lease),
    download-completed(download-ready),
    browser-closed,
  }
}

interface host-core {
  use types.{config, failure};
  get-config: func() -> result<config, failure>;
  set-config: func(expected-revision: string, json: string) -> result<config, failure>;
}

interface host-node {
  use types.{failure, node-input, node-lease};
  read-input: func(node: node-lease) -> result<node-input, failure>;
  set-status: func(node: node-lease, label-key: string, cancellable: bool) -> result<_, failure>;
  clear-status: func(node: node-lease) -> result<_, failure>;
}

interface host-http {
  use types.{failure, media-handle};

  enum method {
    get,
    post,
    put,
    patch,
    delete,
  }

  record header {
    name: string,
    value: string,
  }

  variant part-data {
    text(string),
    media(media-handle),
  }

  record part {
    name: string,
    data: part-data,
  }

  variant body {
    empty,
    bytes(list<u8>),
    multipart(list<part>),
  }

  record request {
    method: method,
    url: string,
    headers: list<header>,
    body: body,
    use-bound-auth: bool,
  }

  record response {
    status: u16,
    headers: list<header>,
    body: list<u8>,
  }

  send: func(value: request) -> result<response, failure>;
}

interface host-browser {
  use types.{capture-lease, download-handle, failure, media-handle, node-lease, tab-lease};

  enum page-state {
    ready,
    sign-in,
    unavailable,
  }

  open-tab: func(url: string) -> result<tab-lease, failure>;
  query-state: func(tab: tab-lease) -> result<page-state, failure>;
  element-present: func(tab: tab-lease, selector: string) -> result<bool, failure>;
  fill-text: func(tab: tab-lease, selector: string, value: string) -> result<_, failure>;
  attach-files: func(tab: tab-lease, selector: string, files: list<media-handle>) -> result<_, failure>;
  arm-capture: func(tab: tab-lease, node: node-lease) -> result<capture-lease, failure>;
  disarm-capture: func(capture: capture-lease) -> result<_, failure>;
  adopt-download: func(capture: capture-lease, download: download-handle) -> result<_, failure>;
}

interface guest-lifecycle {
  use types.{failure, host-event};
  activate: func() -> result<_, failure>;
  deactivate: func();
  on-host-event: func(event: host-event) -> result<_, failure>;
}

interface guest-ui {
  use types.{failure};
  render-settings: func() -> result<string, failure>;
  on-settings-event: func(event-json: string) -> result<string, failure>;
}

interface guest-node-actions {
  use types.{action-input, failure};
  invoke: func(action-id: string, input: action-input) -> result<_, failure>;
}

interface guest-media-provider {
  use types.{failure, media-type, reference};

  record binding {
    provider-id: string,
    settings-json: string,
  }

  record legacy-mapping {
    format-id: string,
    remote-id-key: option<string>,
    model-key: option<string>,
    media-type-key: string,
  }

  record catalog {
    descriptor-json: string,
    model-schemas-json: string,
    legacy-mappings: list<legacy-mapping>,
  }

  record generate-request {
    model-id: string,
    media-type: media-type,
    prompt: string,
    negative-prompt: option<string>,
    mode: string,
    parameters-json: string,
    references: list<reference>,
    reference-order: list<u32>,
  }

  record task-data {
    remote-id: option<string>,
    extra-json: string,
  }

  record remote-artifact {
    url: string,
    expires-at-unix-ms: option<u64>,
  }

  record inline-artifact {
    media-type: media-type,
    bytes: list<u8>,
  }

  variant artifact {
    remote(remote-artifact),
    inline(inline-artifact),
  }

  variant submission {
    pending(task-data),
    completed(list<artifact>),
  }

  variant poll {
    waiting(option<f32>),
    completed(list<artifact>),
    failed,
    cancelled,
  }

  enum cancel-outcome {
    cancelled,
    already-finished,
    unsupported,
    unconfirmed,
  }

  record price-request {
    model-id: string,
    media-type: option<media-type>,
    parameters-json: string,
    reference-metadata-json: string,
  }

  bind: func(value: binding) -> result<catalog, failure>;
  generate: func(request: generate-request) -> result<submission, failure>;
  resume: func(task: task-data) -> result<poll, failure>;
  cancel: func(task: task-data) -> result<cancel-outcome, failure>;
  price: func(request: price-request) -> result<option<string>, failure>;
  balance: func() -> result<option<string>, failure>;
}

world interactive-plugin {
  import host-core;
  import host-node;
  import host-http;
  export guest-lifecycle;
  export guest-ui;
  export guest-node-actions;
}

world media-provider-plugin {
  import host-core;
  import host-http;
  export guest-lifecycle;
  export guest-media-provider;
}

world browser-plugin {
  include interactive-plugin;
  import host-browser;
}
```

On the Rust host, `bindgen!({ path: "wit", world: "interactive-plugin", imports: { default: async | trappable }, exports: { default: async } })` generates async Rust host calls and export invocations for synchronous WIT functions; guests do not use Component Model `async func`, streams, or futures. Every world also imports the type-only `openflow:plugin/types@1.0.0` interface because the `use` declarations elaborate it into the import list, so each host state implements the empty generated `types::Host` trait in addition to the functional host traits. Generated world bindings expose each exported interface through a getter such as `bindings.openflow_plugin_guest_ui()`, and calls are made on the returned `Guest`. Pin `wasmtime = "=48.0.11"` (LTS 48, MSRV 1.95, Apache-2.0 WITH LLVM-exception; `default-features = false` with `component-model`, `async`, `cranelift`, `runtime`, `std`) and `wit-bindgen = "=0.57.1"` (matching the version already in `Cargo.lock`). The SDK builds a Rust `cdylib` for `wasm32-unknown-unknown` using `wit_bindgen::generate!` and `export!`, then wraps it with `wasm-tools 1.254.2 component new`; Wasmtime 48.0.11 resolves `wit-parser` and `wit-component` 0.254.2, so fixture metadata and SDK tooling use the same version. Component signature validation rejects all WASI imports; guest dependencies must not expect filesystem, clock, randomness, thread, or socket imports. Inspect actual imports and exports—including any introduced by the toolchain—with `wasm-tools component wit`. The host never compiles WAT text packages from third parties. [Wasmtime release policy](https://docs.wasmtime.dev/stability-release.html) [Pinned bindgen macro](https://docs.rs/wasmtime/48.0.11/wasmtime/component/macro.bindgen.html) [wit-bindgen 0.57.1](https://docs.rs/wit-bindgen/0.57.1/wit_bindgen/)

## Lifecycle and Capabilities

1. `PluginHost` owns a shared `Engine` and a bounded compilation queue. Each active generation's actor owns its `Store` exclusively, and each configured media provider instance gets its own instantiation. Application indexes clone handles or snapshots under short locks and release immediately. Queued work re-checks generation and deadline before entering the `Store`. Imports triggered by a guest export never re-enter the same actor; completed async events enqueue separately. Share compiled components and immutable catalogs across plugins while isolating `Store`s, leases, and grants.
2. Lifecycle states progress `Pending -> Active -> Draining -> Disabled/Faulted`. Scopes check the phase and register synchronous revocation and async cleanup handles under the same short lock to prevent post-revocation registration. Deactivation closes admission, removes contributions, invalidates the generation and handles, cancels in-flight and queued work, extracts cleanup handles in reverse order, releases the lock, and runs cleanup. An independent supervisor task verifies that child processes, streams, and downloads have closed. Graceful deactivation may invoke `deactivate` under a separate short budget for pure guest cleanup; on fault or interruption, drop the `Store` without relying on guest callbacks. New `Store`s may be started on demand, but repeated faults latch `Faulted` until explicit restart. Never auto-replay calls. When a side effect has crossed an atomic commit boundary, wait for `app` to reconcile and report the outcome; late results must never remount retired UI.
3. Compute deadlines from a monotonic clock before enqueueing. Initial defaults: 10 s for general operations, 5 s for activation, 500 ms for deactivation, and media-specific limits per [Sprint B](02-custom-media-provider.md#invocation-and-recovery). Cap queues at 32 per generation, 8 in-flight calls app-wide, 1 concurrent compile, and at most 16 live `Store`s (evicting idle provider instances). Start each `Store` at 64 MiB total linear memory, 1 MiB Wasm stack, and 10,000,000 fuel per call; calibrate against actual delivery baselines, and cap queues, compilation, resource tables, and copied data independently on the host. Because `StoreLimitsBuilder::memory_size` caps only individual memories, implement `ResourceLimiter` via `Store::limiter` to bound total and per-instance memory and table counts and sizes, distinguishing limit errors from other allocation failures. Isolate compilation from request worker pools so cancellation drops queued or completed work; because in-process compilation cannot guarantee hard preemption, record compile duration and pre-check malformed or overly complex packages against budgets.
4. Enable `Config::epoch_interruption(true)` and `consume_fuel(true)`, run an independent 20 ms epoch ticker, set per-call budgets via `Store::set_fuel`, and use `fuel_async_yield_interval` for cooperative yielding. Set a large epoch deadline when the `Store` is created, because an epoch-interrupted store traps during instantiation without one, then pair `set_epoch_deadline(1)` with `epoch_deadline_callback` to either extend the epoch or fail based on the `Store`'s absolute deadline and cancellation token. The ticker provides coarse-grained preemption while async imports race the shared deadline and cancellation token and pass only remaining budget to sub-operations. `Config::async_support` is a deprecated no-op in the pinned release; calling it fails `--deny warnings`, and async support comes from the `async` Cargo feature. Destroy any `Store` that is cancelled, interrupted, or trapped, and never classify a call whose write may have occurred as safe to retry. [Wasmtime 48.0.11 Config](https://docs.rs/wasmtime/48.0.11/wasmtime/struct.Config.html) [Store](https://docs.rs/wasmtime/48.0.11/wasmtime/struct.Store.html) [ResourceLimiter](https://docs.rs/wasmtime/48.0.11/wasmtime/trait.ResourceLimiter.html)
5. WIT tokens are host-generated random capability references that guests may copy, with all authorization enforced on the host. While the Component Model supports `resource`, `borrow<T>`, and `own<T>` and Wasmtime's `Resource<T>`/`ResourceTable` manage component-resource lifetimes, project, generation, and grant checks are still required; revocable tokens additionally allow host events to address targets across calls. Table entries bind plugin digest/generation, instance, project epoch, symbol or tab/frame, action/capture ID, purpose, and expiration, and release on expiry, revocation, scene switch, or scope exit. Project paths and raw CDP provenance never leave the host. Download commits use `claim -> commit -> consume`, returning the same committed result or a diagnostic error for duplicate tokens. [Wasmtime Component Resource](https://docs.rs/wasmtime/48.0.11/wasmtime/component/struct.Resource.html)
6. `host-http` derives target permissions from the host's live grants and provider bindings, reusing `connectors::WebClient::request` with real deadlines and cancellation in `RequestContext`. Add a plugin-only strict policy that disables `WebClient::request`'s manual redirect loop, uses a direct transport that ignores system/environment proxy settings, validates canonical target origin, all resolved DNS candidates, and the actual connected address, and rejects loopback, private, link-local, and other non-public addresses so system proxies cannot bypass validation. Allowlist request headers, inject credentials strictly on the host with zero overlap with browser profiles, cap responses at 2 MiB, and return only permitted response headers. Multipart media parts must bind to the current call and approved origin and stream from `app`-verified sources. `AppHandle::plugin_http_request` takes the host-constructed `PluginHttpCall` carrying the call deadline, cancellation token and effective grants; there is no caller-supplied timeout or host list.
7. Stable error codes: `plugins.invalid_package`, `plugins.incompatible_version`, `plugins.not_newer`, `plugins.permission_denied`, `plugins.capability_unavailable`, `plugins.resource_limit`, `plugins.trap`, `plugins.timeout`, `plugins.cancelled`, `plugins.legacy_unsupported`, `plugins.invalid_ui`, `plugins.stale_handle`, and `plugins.config_conflict`. Map guest `failure` values through an allowlist, accepting `detail-key` only if present in the package dictionary. Log plugin ID, version, call type, duration, fuel, and stable error code; never log engine backtraces, raw exceptions, arguments, URLs, paths, script/page contents, or credentials at any level.

## Declarative UI and Canvas

Both `guest-ui` exports return a complete JSON tree, and `on-settings-event` receives `{revision,id,kind,value}` with host-assigned, host-validated revisions. Every tree node carries `id`, `type`, `labelKey`, and `a11yKey`, plus the fields listed below. IDs must be stable and unique within their slot. Cap raw JSON at 256 KiB before parsing, depth at 16, nodes at 512, and individual strings at 4 KiB; reject unknown keys, components, event kinds, and invalid bindings. Drop stale revisions and render only validated snapshots. Keep at most one UI interaction in flight, retaining the last valid tree or displaying an error until the new snapshot arrives.

| `type` | Additional Fields and Events |
| --- | --- |
| `column`, `row` | `children`, `spacing` (`tight`, `normal`, `loose`), `alignment` (`start`, `center`, `end`) |
| `heading`, `text`, `divider` | Heading and body use matching text roles; `divider` has no text |
| `badge`, `callout` | `tone` (`neutral`, `success`, `warning`, `danger`) |
| `button` | `variant` (`primary`, `secondary`, `danger`), `disabled`. Click event sends `value: null` |
| `switch`, `textInput` | `value` is boolean or string respectively, plus `disabled`. Commit sends the matching type; `textInput` sends on confirmed commit |
| `progress` | `value` is `null` or a finite number in `0..=1` |

Resolve all visible plugin copy as plain text (no rich text) from `i18n/<locale>.json` (`zh-CN`, `en`), falling back `runtime locale -> base language -> en`. Validate `en` keys for static contributions at install time, and reject new runtime snapshots missing required keys. Display package names and metadata verbatim. Host chrome, confirmations, errors (`error.<code>`), and icon labels use native `rust-i18n`.

Node status may be set only by an active permitted action; UI cancellation revokes host-side capabilities first and notifies the guest asynchronously. `labelKey` and `a11yKey` resolve against the plugin dictionary and are required on interactive nodes (layout containers and dividers may omit labels). Neither status updates nor UI event payloads accept host paths, URLs, HTML, or arbitrary theme values.

`settings.plugin_page` uses the existing settings scroll container and design components. `canvas.node_menu` shows only actions permitted for the active semantic node type and grants. `canvas.node_status` renders read-only transient state scoped to `(project epoch, canvas, symbol, plugin generation, lease)` with best-effort targeted cancellation after host revocation, kept independent of `TaskState`/`SemanticTaskState`, `RunBarPhase`, persisted outputs, and DAG scheduling; clear transient projections on node removal, project close, or generation replacement. GPUI event handlers call `AppHandle`, rendering reads cached snapshots only, and `AppEvent` desynchronization triggers a refresh. `crates/ui/src/plugin_ui.rs::render_ui_tree` renders the strongly typed tree re-exported by `app`; it never renders unvalidated JSON. Settings navigation follows `settings-plugins`, the home `plugins` route hosts the plugin list and install management, and configuration opens from plugin entries while preserving existing FFmpeg and local-model settings entries. Follow GPUI Kit, `AppTheme`, E0 settings hierarchy, stable `ElementId`s, focus restoration, keyboard navigation, single scroll ownership, and semantic theme tokens per [UI rules](../../../crates/ui/AGENTS.md), [components](../../design/COMPONENTS.md), and [screen specifications](../../design/SCREENS.md). Installation uses native `Dialogs` with explicit permission confirmation; uninstall and optional permanent deletion use separate confirmations.

## Implementation and Acceptance

| Step | Files and Wiring | Acceptance |
| --- | --- | --- |
| A1 · Package and ABI | `Cargo.toml`, `crates/plugins/Cargo.toml`, `src/plugins.rs`, `src/contracts.rs`; add `package.rs`, `manifest.rs`, `wit/plugin.wit` in `crates/plugins`. Define `VerifiedPackage`, `PermissionGrants`, `PluginError`. Expose `PluginHost::inspect` as read-only verification. Reuse the exact ZIP version and minimal feature set from `crates/connectors/Cargo.toml` and `crates/workspace/Cargo.toml` plus existing SemVer and digest crates, updating only related lockfile resolutions | Verify minimal components for both Sprint A worlds, unknown-import rejection, and consistency of actual imports/exports and digest. Exercise install with valid packages and malformed fixtures (path traversal, symlinks, ZIP64, duplicate names, expansion overflow) |
| A2 · Runtime and Instances | `crates/plugins/src/{runtime,scope,ui_schema}.rs`. Implement `PluginHost::load/unload`, `PluginHandle`, `PluginScope`, `HostServices`, and typed world calls. Verify provider `bind` and poll responses against a fake host | Component fixtures cover infinite loops, memory growth, queued cancellation, hanging imports, traps, registration during shutdown, mid-run revocation, and isolation between two plugins. Pass `cargo check -p plugins` |
| A3 · Wiring and Semantic Scope | Add the `plugins` workspace dependency to `crates/app/Cargo.toml`; hold the coordinator in `Shared` across `crates/app/src/{app,runtime,startup,contracts}.rs`. Follow app startup order: acquire the data-directory lease, read global settings, restore the last project, load and publish enabled plugins during business port assembly, and shut down in reverse order on exit. Add `plugins_runtime.rs` and `adapters/plugin_host.rs`. Expose inspect/install/list/set-enabled/revoke/uninstall, settings queries/events, and node action/status/cancel calls. Scope `AppEvent` notifications by plugin generation and project. Define `PluginStorage` implemented by `app`, and verify active symbol and action visibility via `semantic_run.rs::SemanticRunScope` and `semantic_canvas.rs::open_semantic_canvas`; Sprint C wires external delivery | Pass `cargo check -p app` and `cargo test -p workspace --test integration -- settings:: operations::`. Verify post-confirmation package replacement, failed upgrade rollback, unknown settings round-trips, read-only legacy inventory, project switching, and install grants in a temporary data directory |
| A4 · Native UI | `crates/ui/src/plugin_ui.rs`, `home/plugins.rs::PluginsView`, `settings/shell_and_general.rs::render_plugins`, and `canvas/nodes/semantic.rs::node_menu` called from `SemanticCanvasPanel::open_node_menu` (triggered by the `GraphTarget::Node` branch of `GraphEvent::ContextMenu` in `handle_event`), appending plugin actions from `app` to the existing semantic node menu | Pass `cargo test -p ui --test integration -- style_hygiene:: i18n:: semantic_canvas::`. Capture plugin settings, permission dialogs, and node menus with `ui_snapshot` in Light/Dark, `zh-CN`/`en`, and 1280 and 960×700, checking focus and cancellation |
| A5 · Plugin Authoring Guide | After A1–A4 land, verify contracts against the host's actual WIT, manifest, and package validator and deliver a self-contained English guide at `docs/plugins/authoring.md` for external authors and LLMs. Cover project scaffolding, every `plugin.toml` field and constraint, complete WIT with mandatory exports and availability per world, permissions, error codes, declarative UI component table, `i18n/` files, common rejection reasons, and exact build, validate, package, install, and run commands (`cargo build`, `wasm-tools component new`, `wasm-tools validate`, and `zip` for `.ofplugin`). Place three standalone runnable examples under `examples/plugins/{settingsPage,nodeAction,mediaProvider}/` with complete copyable file contents in the guide | Give an LLM agent with no prior knowledge of the repository only the guide, have it build and package plugins from scratch in an empty directory, and install and run them in the real host (settings page and node action via native UI; media provider via Sprint A's ABI acceptance entry point, with business wiring in Sprint B). Fix every omission found and re-verify from scratch |

Acceptance fixtures use offline packages, minimal WIT components, clean temporary user directories, sanitized legacy settings, and isolated projects covering config conflicts, cross-project token replay, post-timeout side-effect states, and zero sensitive fields in logs. SDK commands: `cargo build --locked --target wasm32-unknown-unknown`, `wasm-tools component new <core.wasm> -o <plugin.wasm>`, `wasm-tools validate <plugin.wasm>`. Host checks: `cargo fmt --check`, `cargo clippy --workspace --all-targets --all-features -- --deny warnings`, and `cargo metadata --locked --no-deps --format-version 1`.
