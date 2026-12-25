# `plugins`

> Priority: P3　Owner agent: unassigned　Type: business crate　Location: `crates/plugins/`

## Responsibilities

The plugin kernel loads plugins as **WebAssembly components** through Wasmtime and WIT; the host renders the declarative settings tree with GPUI, and no JavaScript runs in the process.

- **Packages and manifests**: validate `.ofplugin` archives, parse `plugin.toml`, apply SemVer upgrade rules, validate permissions, contributions, config fields and localization, and produce an `InspectedPackage` for install confirmation.
- **Host and generations**: compile components, keep one actor and one `Store` per active generation, cache compiled components by package digest, and enforce deadlines, fuel, memory, queue and store limits.
- **WIT interfaces**: the `interactive-plugin`, `media-provider-plugin` and `browser-plugin` worlds in `openflow:plugin@1.0.0`, plus the media-only `openflow:plugin@1.1.0` and `openflow:plugin@1.2.0` worlds; host imports for configuration, node input and status, HTTP, host media and audio conversion; guest exports for lifecycle, settings, node actions and media providers.
- **Capability scopes**: issue opaque `NodeLease`, `MediaHandle` and leased-media tokens bound to plugin digest, generation and project epoch, resolve them on host calls, and revoke them with the generation.
- **Declarative UI**: parse and bound the guest's JSON settings tree, validate interaction events against the rendered revision, and resolve package localization dictionaries.
- **Media provider ABI**: typed catalog, generate, resume, cancel, price and balance calls through `ProviderHandle`, with reference leases, staged results, bound-auth evidence and per-purpose deadlines. Provider registration, settings, credentials and recovery belong to `app` and `providers`.

## master reference

Paths are relative to the repository root; view them with `git show master:<path>`.

| Path | Content | Keep | Discard |
|---|---|---|---|
| `apps/server/src/utils/plugins/install.ts` (`skillZip`, `skillArchive`, `installSkill`) | Installation: nodes (`.umd.js` with the header comment `/*! openflowNode:{...} */` containing `version`, must export `openflowNodes.<name>`), document extensions, tools, skills (Markdown, ZIP, TAR / TAR.GZ); SemVer comparison (`requireNewerVersion`); install time `pluginInstalledAt` (the last successful install including updates); `skillZip` validates stored and Deflate entries, the directory and declared sizes before bounded decompression, never extracts the archive directly to disk, and rejects complex PAX/GNU extensions; `force` overwrite and market version `marketVersion` | SemVer upgrade rules and the install record for plugin packages; the ZIP validation rules used by `.ofplugin`; the validation idea that file names match export names | static checks of `.umd.js` and JS source, Bun module cache handling, skill and team archive handling (owned by the Agent skill and team catalogs) |
| `apps/server/src/utils/conf/index.ts` | Top-level settings types for `conf` | the legacy settings keys remain preserved by `app`; installed plugin configuration lives in its own file (see [Data format](#data-format)) | the JS config library, `nodeConfigs` / `toolConfigs` / `extConfigs` as the storage of new plugin configuration |
| `apps/server/src/utils/plugins/initialize.ts`, `apps/server/src/utils/plugins/initializeExt.ts` | Sync built-in plugins into the data directory: version sync overwrites only matching built-in single files, and `rename` within the same directory preserves the old file on failure | none: the Rust application bundles no script plugins, so there is no built-in plugin sync | JS files and the built-in sync mechanism |
| `apps/server/src/utils/plugins/nodes.ts`, `apps/server/src/utils/plugins/tools.ts`, `apps/server/src/utils/plugins/ext.ts`, `apps/server/src/utils/plugins/modelContext.ts`, `apps/server/src/utils/plugins/development.ts` | List installed plugins, enable and disable, configuration cleanup (`cleanNodeMenuSettings`: scan only installed file names; keep configuration for disabled nodes; disable only once for old pre-upgrade installs), model context, plugin development assistant | read-only legacy inventory: file naming, the `.disabled` marker, install time, and the `plugins.legacy_unsupported` result in `app` | enabling or executing legacy plugins, configuration cleanup, model context and the development assistant |
| `apps/server/src/lib/nodeMenu.ts` | Node menu: `NodeMenuItem`, `StoredNodeMenuItem` (a string, or `{type, alias?, hidden?}`, or a group); `normalizeNodeMenu` (old configurations deeper than three levels promote children and keep hidden state), `resolveNodeMenu`, `filterNodeMenu`, `serializeNodeMenu` | none in this crate: node menu normalization has no Rust consumer and is deferred with the legacy project migration; `app` preserves `settings.general.nodeMenu` as raw data | the menu model and normalization rules; they are not implemented by the plugin kernel |
| `packages/nodeScaffold/`, `nodeShared/`, `toolScaffold/`, `extScaffold/`, `teamScaffold/` (readme) | Scaffold conventions: node skeleton (title bar, content card, connection points), fixed output structure, input reading, events, plugin localization (`i18n/*.json` inside the plugin directory merged into the artifact), shared Markdown editing dependencies | the vocabulary of node actions, media types and `i18n/<locale>.json`; the capability requirement behind events and status | Vue components, Vite builds, node/tool/extension scaffolds (the three worlds expose settings pages, node actions and media providers only) |
| `packages/pluginServer/src/`, `apps/server/src/utils/pluginServer/`, `routes/pluginServer/`, and the "HTTP and WebSocket service" section of `packages/extScaffold/readme.md` | Plugin background service: HTTP and WebSocket routes, 30-second handshake, 8 MB whole-message limit, in-process leases | the capability requirement (plugins need background logic and bidirectional messages) → replaced by WIT exported functions and host events | **HTTP and WebSocket themselves** (no listening ports) |
| `packages/tools/*` (`askUser`, `assetOperator`, `browser`, `canvas`, `ffmpeg`, `pluginDeveloper`, `sandbox`, `skillOperator`, `webFetch`, `webSearch`, `workspace`) | **Built-in tools**: names, parameter schemas, execution modes | these become built-in Rust tools registered by `app` with `agent`; keep the idea of a third-party tool interface for a later world | `sandbox` (a JS sandbox with no counterpart; command execution is provided by `agent`'s `exec_command` inside the macOS sandbox and is not a plugin capability) |
| `packages/ext/*` (`canvasNode`, `image`, `md`, `media`, `txt`) | Built-in file extensions: suffix associations, metadata (`id`, `displayName`, `icon`, `extensions`, `resourceKind`, `text`) | suffix associations and metadata (the association table in `settings`) | built-in extensions become built-in `ui` views; third-party extensions wait for a declarative document world |
| `apps/server/src/routes/plugins/`, `nodes/`, `tools/`, `ext/` | List, install, enable, configure, uninstall | business behavior: confirmation before install and explicit confirmation before deletion, owned by `app` | route shells |
| `packages/skills/canvas/SKILL.md`, `packages/teams/storyboardTeam/team.json` | Skill and team content | content stays usable; it is owned by the Agent skill and team catalogs, not by this crate | any plugin installation path for skills or teams |

## Boundaries (what this module does not do)

- **Does not render interfaces**: it defines and validates `UiTree`, `UiNode` and `UiContent`; `app` re-exports the types and `ui` renders them.
- **Does not write files**: `app` implements `PluginStorage` over `workspace` and owns package, registry and configuration files. This crate validates, loads and calls.
- **Does not install, enable, revoke or uninstall plugins**: `app` owns the registry, install tickets, generation publication and `AppEvent` notifications.
- **Does not run JavaScript**: old `.umd.js` nodes, `.js` tools and extensions are never loaded. `app` lists them read-only and reports `plugins.legacy_unsupported`.
- **Does not listen on the network**: plugin background logic is a Wasm exported function; HTTP is a host import implemented by `app`.
- **Does not own skills or teams**: their packages and content belong to the Agent skill and team catalogs.
- **Does not normalize node menus**: stored legacy menus are preserved as raw settings by `app`; the semantic canvas builds its menu from built-in actions plus declared plugin node actions in `ui`.
- **Does not decide built-in tools, providers or node types**: built-in tools are registered by `app`, built-in providers by `providers`, and node rendering by `ui`.
- **Does not depend on other business crates**.

## Allowed dependencies

Internal: `types`, `logging`. Third-party:

| Purpose | Choice | Notes |
|---|---|---|
| Wasm runtime | `wasmtime` 52.0.1, component model | `default-features = false` with `async`, `component-model`, `cranelift`, `runtime`, `std`; fuel, epoch interruption, memory and stack limits |
| Host bindings | `wasmtime::component::bindgen!` | one invocation per world and WIT version: `path = "wit"` for the 1.0.0 worlds, `path = "wit/v1_1"` and `path = "wit/v1_2"` for the media worlds |
| Serialization | `serde`, `serde_json`, `toml` | manifest, registry and configuration JSON, localization dictionaries |
| Version | `semver` 1.0.28 | upgrade precedence |
| Verification | `sha2` 0.11.3 | package digest |
| Compression | `zip` 9.10.1 | `.ofplugin` archives; `default-features = false` with `deflate-flate2-zlib-rs`, same as `connectors` and `workspace` |
| URLs and origins | `url` | canonical permission origins |
| Path normalization | `unicode-normalization` | case-folded and NFC collision checks |
| Tokens | `uuid` | random capability tokens |
| Async | `tokio`, `futures` | actor tasks, timers, channels, boxed futures |
| Test fixtures | `wat` 1.264.0, `wit-component` 0.264.0, `wit-parser` 0.264.0, `zip`, `flate2`, `tempfile` | development and `test-support` only; versions match the WIT line inside Wasmtime 52.0.1 |

## Design

### Plugin worlds

Three WIT worlds are defined in [`crates/plugins/wit/plugin.wit`](../../../crates/plugins/wit/plugin.wit), package `openflow:plugin@1.0.0`. A media-only package may instead target [`crates/plugins/wit/v1_1/plugin.wit`](../../../crates/plugins/wit/v1_1/plugin.wit), package `openflow:plugin@1.1.0`, or [`crates/plugins/wit/v1_2/plugin.wit`](../../../crates/plugins/wit/v1_2/plugin.wit), package `openflow:plugin@1.2.0`. The manifest's `world` field selects one; every export declared by that world is mandatory. `supports_wit_version` accepts `1.0.0` for every world and `1.1.0` or `1.2.0` only for `media-provider-plugin`; `parse_manifest` returns `plugins.incompatible_version` otherwise.

| World (`world` value) | Imports (provided by the host) | Exports (implemented by the plugin) | Activation |
|---|---|---|---|
| `interactive-plugin` | `host-core`, `host-node`, `host-http` | `guest-lifecycle`, `guest-ui`, `guest-node-actions` | `load` instantiates and calls `activate` |
| `media-provider-plugin` (1.0.0) | `host-core`, `host-http` | `guest-lifecycle`, `guest-media-provider` | `load` instantiates and calls `activate` |
| `media-provider-plugin` (1.1.0) | `host-core`, `host-http`, `host-media` | `guest-lifecycle`, `guest-media-provider` | `load` instantiates and calls `activate` through the 1.1.0 linker |
| `media-provider-plugin` (1.2.0) | `host-core`, `host-http`, `host-media` with `convert-audio` | `guest-lifecycle`, `guest-media-provider` with `submission::deferred` | `load` instantiates and calls `activate` through the 1.2.0 linker |
| `browser-plugin` | `interactive-plugin` imports plus `host-browser` | the `interactive-plugin` exports | not activatable: `inspect` accepts the package and reports `abi_checked = false`; `load` returns `plugins.capability_unavailable` |

The media versions have separate bindgens and linkers (`media_abi`, `media_abi_v1_1` and `media_abi_v1_2`). `inspect` and `load` select the linker from `manifest.wit_version()`, and a component built for another version fails ABI validation with `plugins.incompatible_version`. The six provider command handlers call one `MediaGuest` wrapper (`V1_0`, `V1_1` or `V1_2`) that converts the version-neutral kernel request types into the generated guest types, so the command path is otherwise shared. The 1.2.0 guest world adds `submission::deferred(option<f32>)`, mapped to `ProviderSubmission::Deferred`, and `host-media.convert-audio`; the other guest calls are byte-identical to 1.1.0. Domain `providers.*` codes are preserved for every media version from 1.1.0 onward.

- Every world also imports the type-only `types` interface, because `use types.{...}` elaborates it into the world's import list. The host provides the empty generated `types::Host` implementation in addition to the functional host traits.
- World bindings expose each exported interface through its own getter, for example `bindings.openflow_plugin_guest_ui().call_render_settings(&mut store)`. Host import methods return `wasmtime::Result<Result<T, Failure>>`: `Ok(Err(..))` delivers a WIT failure, `Err(..)` traps.
- `interactive-plugin` covers three capabilities in one world: a settings page (`settings_page = true`), node actions declared in `[[contributions.node_actions]]`, and per-node status updates during an action. It has no node rendering export; canvas node types stay built-in.
- `media-provider-plugin` covers one or more media provider contributions declared in `[[contributions.media_providers]]`. The host stays opaque to provider domain data: catalogs, model schemas, parameters and reference metadata travel as bounded JSON strings.
- `browser-plugin` freezes the managed-browser interface for a later activation gate; no `host-browser` linker is built and no business code calls it.

### Load and call pipeline

1. `PluginHost::inspect` parses the ZIP and manifest, validates localization, compiles the component, and pre-instantiates the linker for `interactive-plugin` or `media-provider-plugin` to verify imports and exports. It returns the manifest, SHA-256 digest, archive and unpacked byte counts, entry count and `abi_checked`. The browser world type-checks as a component but has no ABI check.
2. `PluginHost::load` verifies the package again, compiles or reuses the cached component, acquires a live-store permit, allocates a `PluginGeneration`, creates the `PluginScope`, instantiates the component and calls `activate` within the activation budget. Only after activation succeeds does it publish the handle and generation.
3. Each typed `PluginHandle` call selects a `CallPurpose`; the handle creates the `CallContext` with the purpose's deadline (the general timeout, or the provider deadline for `bind`, `generate`, `resume`, `cancel`, `price` and `balance`), then sends it through a bounded command channel to the generation's actor. Provider handles attach their `ProviderAuth` and `ProviderDispatch` to the context. `ProviderDispatch` counts the HTTP requests that may have reached the provider and records whether the last one failed on the network. The guest still receives `plugins.capability_unavailable` for a network failure; `app` uses the dispatch record to report `providers.not_submitted` when nothing was sent, `providers.result_unknown` when a `generate` request may have arrived, and `providers.network` for `price`, `balance` and `cancel`. The actor re-checks the deadline before entering the store, resets fuel, sets the epoch deadline and races the guest call against cancellation and the deadline. Calls on one generation are serialized; generations share the engine and compiled components but not stores, scopes or grants. Media provider stores use the media fuel and memory budgets; interactive and browser stores keep the general ones. The deadline lives in a shared `CallDeadline` handle so a 1.2.0 `resume` that starts a `host-http.send-staged` download can extend its own call to the catalog download budget (at most 5 minutes); the actor and the waiting handle observe the later deadline, and every other resume call keeps the 60-second cap.
4. `PluginHost::unload_generation` closes admission, sets `Draining`, cancels the generation token, waits for the actor to call `deactivate` within the deactivation budget, aborts the actor if it overruns, records `Disabled` (or keeps `Faulted`), removes the generation and revokes every scope token. `unload` applies the same sequence to every generation of one plugin.
5. A guest trap, timeout or cancellation during a call marks that generation `Faulted`, drains its queue with `plugins.cancelled`, and stops its actor. Other generations and the host remain usable. No call is replayed automatically.

### Permissions and capability tokens

`[permissions]` declares everything a package can call; defaults are empty. The install flow approves the canonical permission list, and `app` stores the approved grants. Every host import is gated on the intersection of the live manifest declaration and the user grants.

| Permission | Values | Enforced by |
|---|---|---|
| `network_origins` | list of canonical HTTPS origins | `app`'s plugin HTTP adapter: exact scheme, IDNA host and default port match; public DNS names only |
| `loopback` | boolean, 1.2.0 media packages only | `app`'s plugin HTTP adapter: `http://127.0.0.1:<port>` only, exact port, bound auth, a host-written per-provider origin confirmation, and a declared path prefix |
| `node_read` | boolean | `read_node_input`, only during a node action and only when `node_read` is granted |
| `node_status` | boolean | `set_status` / `clear_status`, only while the bound action is active, its declared node types include the node's media type, and `node_status` is granted |
| `node_output` | boolean | declared and approved; no host import consumes it, it is reserved for output import |
| `browser_control_origins`, `browser_external_origins`, `browser_signin_origins`, `browser_attach`, `browser_capture` | origins and booleans | part of the frozen `browser-plugin` interface; not enforced until that world can be activated |

`PluginScope` issues capability tokens after `app` has validated a live target. Guests only ever hold token strings; paths, URLs and project identities never leave the host. Packages are untrusted input: archive paths are validated before any read, no package path is used for a host write, and the kernel stores no credentials or secrets.

- `NodeBinding` carries project ID, epoch, read revision, canvas path, canvas revision, canvas snapshot version, symbol, node revision, media type and optional action ID. `PluginScope::issue_node` returns a `NodeLease`; the runtime resolves it before calling `HostServices`, and `app` then re-checks the live project epoch, read revision, symbol revision, media type and grants, plus the owning canvas for status updates.
- `MediaBinding` carries a media ID and media type. `read_node_input` issues a `MediaHandle` for each reference before handing the input to the guest; interactive and browser requests use those handles.
- `MediaLease` carries verified reference bytes (`Arc<[u8]>`), its MIME type and binding. `ProviderHandle::lease_media` inserts the leases into the scope's leased map and returns a `MediaLeaseGuard` whose `Drop` revokes them; the app holds the guard for the provider call. `host-media.info` and `read`, and `host-http` `body::media`, resolve only the leased map; a handle outside it returns `plugins.permission_denied`. One lease is capped at 100 MiB, the leased total at 512 MiB per plugin generation, and leases expire with the 30 minute media handle TTL.
- Tokens are random UUID strings. Node leases expire after 600 seconds, media handles and media leases after 1800 seconds, and a scope holds at most 4096 live entries; exceeding the cap returns `plugins.resource_limit`. Resolving an expired, revoked, cross-project or wrong-generation token returns `plugins.stale_handle`. `revoke_all` and a project switch clear the leased map.

### Lifecycle

| State | Meaning |
|---|---|
| `Pending` | reserved for a generation that exists but has not been published; `load` returns only after activation, so callers do not observe this state |
| `Active` | activation succeeded; new calls are accepted |
| `Draining` | admission is closed, the generation token is cancelled, and the actor is running or awaiting its deactivation budget |
| `Disabled` | the actor stopped, or was aborted after the deactivation budget, and the generation was unloaded |
| `Faulted` | a guest call trapped, timed out or was cancelled; the generation accepts no further calls and stays faulted until it is unloaded |

`PluginState` is exposed through `PluginHandle::state` and `PluginSummary::state`. `PluginHost::active` returns the current generation for an ID, and `list` returns every retained generation with its digest and state. A plugin ID can have more than one retained generation during an upgrade; `PluginHandle::generation` identifies the exact one.

### Resource limits and cancellation

`HostConfig` supplies the runtime handle and every limit. Defaults:

| Setting | Default | Effect |
|---|---|---|
| `max_call_fuel` | 10,000,000 | fuel per interactive or browser call, reset before entering the store |
| `media_call_fuel` | 1,000,000,000 | fuel per media provider call |
| `general_timeout` | 10 s | interactive and browser `PluginHandle` calls |
| `provider_bind_timeout` | 15 s | `ProviderHandle::bind` |
| `provider_generate_timeout` | 60 s | `ProviderHandle::generate` |
| `provider_generate_long_timeout` | 20 min | upper bound for a provider-supplied generate override |
| `provider_resume_timeout` | 60 s | `ProviderHandle::resume`; a 1.2.0 provider may extend one call that stages a download to its catalog download budget |
| `provider_cancel_timeout` | 30 s | `ProviderHandle::cancel` |
| `provider_price_timeout` | 8 s | `ProviderHandle::price` |
| `provider_balance_timeout` | 20 s | `ProviderHandle::balance` |
| `activation_timeout` | 5 s | component instantiation and `activate` |
| `deactivation_timeout` | 500 ms | `deactivate` and actor stop |
| `max_queued_calls` | 32 | bounded command channel per generation |
| `max_inflight_calls` | 8 | normal calls across the host |
| `max_long_inflight_calls` | 2 | long media generate calls, kept apart from the normal pool |
| `max_live_stores` | 16 | instantiated generations across the host |
| `max_memory_bytes` | 64 MiB | total linear memory growth per store |
| `max_wasm_stack_bytes` | 1 MiB | Wasm stack |
| `epoch_tick` | 20 ms | engine epoch increment interval |

The engine enables the component model, fuel and epoch interruption. `load` compiles components one at a time on a blocking worker and caches them by package digest; `inspect` compiles synchronously in the caller's install task. Each store is created with a large epoch deadline, because an epoch-interrupted store traps during instantiation without one; every call then sets a deadline of one epoch and the callback returns `UpdateDeadline::Interrupt` once the call's cancellation token is set or its deadline has passed. Load-time compilation and activation are bounded by the activation timeout.

A call records an absolute deadline before enqueueing. The queue, the guest and every async host import share that deadline: `HostServices` receives the same `CallContext`, and an import that finishes after cancellation or the deadline is treated as failed. Queue overflow returns `plugins.resource_limit`; cancellation returns `plugins.cancelled`; deadline expiry returns `plugins.timeout`; fuel exhaustion, memory or table growth failure return `plugins.resource_limit`; other traps return `plugins.trap`. Interrupt classification consults the cancellation token and deadline first, so a cancellation is not reported as a trap. After a faulted or cancelled call the store is dropped; only clean `Disabled` unloads call `deactivate`. Provider calls report progress through `ProviderPoll::Waiting`; settings and node actions report no intermediate progress.

Host-side effects belong to `app`: configuration and node status writes go through `workspace`'s revision-checked commit boundary, and HTTP requests are external side effects. A call that may have written or sent before cancellation or timeout is never replayed; `app` verifies the stored revision or the remote outcome and reports it.

### Platforms

Execution is WebAssembly and has no platform branch. Package, registry and configuration paths, file locking and owner-only permissions belong to `workspace`; managed-browser activation belongs to `app` and the Google Flow validation gate. No plugin test needs a GPU, an external service or a platform-specific binary.

### Declarative UI

`guest-ui` returns a complete JSON tree as a string. `UiTree::parse` builds an immutable `UiTree`; `UiSnapshot` pairs it with a host-assigned revision that increments on every successful render or event. The host never renders unvalidated JSON.

| Node | Fields and defaults |
|---|---|
| `column`, `row` | `children`; `spacing` (`tight`, `normal`, `loose`, default `normal`); `alignment` (`start`, `center`, `end`, default `start`) |
| `heading`, `text`, `divider` | `heading` and `text` require `labelKey`; `divider` renders no text |
| `badge`, `callout` | `tone` (`neutral`, `success`, `warning`, `danger`, default `neutral`) |
| `button` | `variant` (`primary`, `secondary`, `danger`, default `secondary`), `disabled` (default `false`); click sends `null` |
| `switch` | `value` (default `false`), `disabled` (default `false`); commit sends a boolean |
| `textInput` | `value` (default empty), `disabled` (default `false`), optional `placeholderKey`; commit sends a string |
| `progress` | `value` is `null` or a finite number in `0..=1` |

Every node has an `id` (at most 64 characters) that is unique across the tree, an optional `labelKey` and a11y key of at most 4096 characters, and no field that belongs to another component. Text-bearing nodes require `labelKey`; interactive nodes require `a11yKey`; a tree contains at most one primary button. Unknown keys, component types, enum values and duplicate JSON keys are rejected with `plugins.invalid_ui`. Limits: 256 KiB of raw JSON, 512 nodes, depth 16, and 4096 characters per string.

`UiEvent` carries the snapshot revision, node ID, `click` or `commit`, and a value; the runtime rejects a revision other than the last successful render with `plugins.stale_handle`, validates the event against the last tree, then calls `on_settings_event`. Interaction failures return an error without changing the last valid tree, and a failed parse does not fault the generation.

All visible copy resolves through the package dictionaries with the fallback `runtime locale -> base language -> en`. `en` is mandatory in every package, and `en` must contain every static `label_key` used by node actions. Host chrome, errors and icon labels are localized by `ui`; the kernel produces no UI text.

### Media provider adapter

`PluginHandle::provider(provider_id)` is available only for an `Active` generation in the `media-provider-plugin` world and only for an ID declared in `[[contributions.media_providers]]`; otherwise it returns `plugins.stale_handle`, `plugins.capability_unavailable` or `plugins.permission_denied`. `ProviderHandle` exposes the six guest calls:

- `bind` returns the descriptor JSON, the model schema JSON and legacy task mappings.
- `generate` returns either pending task data or a completed artifact list; artifacts are remote URLs with optional expiry or inline bytes.
- `resume` returns waiting progress as an optional fraction, completion, failure or cancellation.
- `cancel` returns `cancelled`, `already_finished`, `unsupported` or `unconfirmed`.
- `price` and `balance` return optional JSON strings.

`ProviderTaskData.remote_id` is optional. The kernel treats all provider JSON as opaque bounded strings; `app` and `providers` validate the domain schema, credentials, HTTP policy, downloads and recovery state.

A 1.2.0 `generate` may return `submission::deferred(wait)`. The kernel exposes it as `ProviderSubmission::Deferred(Option<f32>)` and never persists any part of the request; `app` owns the readiness retry loop, re-leases reference bytes each attempt, and calls `generate` again with the same request. A `ProviderHandle` may carry a generate timeout override from the provider catalog. `PluginHandle::request` caps that override at `provider_generate_long_timeout`, gives any generate call whose deadline exceeds `provider_generate_timeout` a permit from the separate `max_long_inflight_calls` semaphore, and keeps every other call in the normal `max_inflight_calls` pool. A long call therefore cannot starve normal calls made to other generations. `host-media.convert-audio` runs the configured FFmpeg through `HostServices::convert_audio` under a two-permit audio conversion semaphore and a 30 second limit; it never returns the input bytes on failure.

### Legacy plugins

Legacy script content is never executed. `app` scans `nodes/*.umd.js`, `tools/*.tool.js`, `ext/*.ext.js` and `ext/ext-*.umd.js` read-only, honors `.disabled` markers, records install time and reports every entry with `plugins.legacy_unsupported`. The kernel does not parse skill or team archives and does not normalize stored node menus; `app` preserves the raw settings keys and the semantic canvas builds its menus from built-in actions plus declared node actions.

## Contracts

### Provided

```rust
pub struct PluginHost { }
impl PluginHost {
    pub fn new(config: HostConfig) -> Result<Self, PluginError>;
    pub fn inspect(&self, package: &[u8]) -> Result<InspectedPackage, PluginError>;
    pub async fn load(
        &self,
        package: Vec<u8>,
        grants: PermissionGrants,
        services: Arc<dyn HostServices>,
    ) -> Result<PluginHandle, PluginError>;
    pub async fn unload(&self, id: &PluginId) -> Result<(), PluginError>;
    pub async fn unload_generation(
        &self,
        id: &PluginId,
        generation: PluginGeneration,
    ) -> Result<(), PluginError>;
    pub fn active(&self, id: &PluginId) -> Option<PluginHandle>;
    pub fn list(&self) -> Vec<PluginSummary>;
}
```

`new` fails with `plugins.capability_unavailable` when the engine or a linker cannot be built. `inspect` returns `plugins.invalid_package` for malformed archives, manifests or components, and `plugins.incompatible_version` for a wrong WIT version or a component whose imports or exports do not match the selected world. `load` adds `plugins.timeout`, `plugins.trap` and any guest `activate` failure (including `plugins.permission_denied`), and returns `plugins.resource_limit` when the live-store budget is exhausted. `unload` on an unknown ID is a no-op; unloading one generation of a multi-generation plugin leaves the others loaded.

```rust
#[derive(Clone)]
pub struct PluginHandle { }
impl PluginHandle {
    pub fn id(&self) -> &PluginId;
    pub fn manifest(&self) -> &PluginManifest;
    pub fn digest(&self) -> &PackageDigest;
    pub fn generation(&self) -> PluginGeneration;
    pub fn state(&self) -> PluginState;
    pub fn scope(&self) -> &PluginScope;
    pub fn translate(&self, locale: &str, key: &str) -> Option<String>;
    pub async fn render_settings(&self, cancel: CancellationToken) -> Result<UiSnapshot, PluginError>;
    pub async fn settings_event(
        &self,
        event: UiEvent,
        cancel: CancellationToken,
    ) -> Result<UiSnapshot, PluginError>;
    pub async fn invoke_node_action(
        &self,
        action_id: &str,
        input: NodeActionInput,
        cancel: CancellationToken,
    ) -> Result<(), PluginError>;
    pub async fn notify_host_event(&self, event: HostEvent) -> Result<(), PluginError>;
    pub fn provider(&self, provider_id: &str) -> Result<ProviderHandle, PluginError>;
}
```

`render_settings` and `settings_event` return `plugins.capability_unavailable` when the manifest does not declare a settings page. `invoke_node_action` takes a `NodeActionInput` whose lease was issued for the same generation and action. Every call returns `plugins.stale_handle` once the handle's generation is no longer `Active`, and `plugins.cancelled` or `plugins.timeout` for the corresponding cancellation.

```rust
#[derive(Clone)]
pub struct ProviderHandle { }
impl ProviderHandle {
    pub fn provider_id(&self) -> &str;
    pub async fn bind(
        &self,
        binding: ProviderBinding,
        cancel: CancellationToken,
    ) -> Result<ProviderCatalog, PluginError>;
    pub async fn generate(
        &self,
        request: ProviderGenerateRequest,
        cancel: CancellationToken,
    ) -> Result<ProviderSubmission, PluginError>;
    pub async fn resume(
        &self,
        task: ProviderTaskData,
        cancel: CancellationToken,
    ) -> Result<ProviderPoll, PluginError>;
    pub async fn cancel(
        &self,
        task: ProviderTaskData,
        cancel: CancellationToken,
    ) -> Result<ProviderCancelOutcome, PluginError>;
    pub async fn price(
        &self,
        request: ProviderPriceRequest,
        cancel: CancellationToken,
    ) -> Result<Option<String>, PluginError>;
    pub async fn balance(&self, cancel: CancellationToken) -> Result<Option<String>, PluginError>;
}
```

`bind` rejects a provider ID that differs from the handle's with `plugins.permission_denied`.

```rust
pub struct HostConfig { }
impl HostConfig {
    pub fn new(runtime: tokio::runtime::Handle) -> Self;
    pub fn with_max_call_fuel(self, fuel: u64) -> Self;
    pub fn with_general_timeout(self, timeout: Duration) -> Self;
    pub fn with_activation_timeout(self, timeout: Duration) -> Self;
    pub fn with_deactivation_timeout(self, timeout: Duration) -> Self;
    pub fn with_max_queued_calls(self, calls: usize) -> Self;
    pub fn with_max_inflight_calls(self, calls: usize) -> Self;
    pub fn with_max_live_stores(self, stores: usize) -> Self;
    pub fn with_max_memory_bytes(self, bytes: usize) -> Self;
    pub fn with_max_wasm_stack_bytes(self, bytes: usize) -> Self;
    pub fn with_epoch_tick(self, tick: Duration) -> Self;
}
```

```rust
#[derive(Clone)]
pub struct PluginScope { }
impl PluginScope {
    pub fn new(
        plugin: PluginId,
        digest: PackageDigest,
        generation: PluginGeneration,
        grants: PermissionGrants,
    ) -> Self;
    pub fn plugin_id(&self) -> &PluginId;
    pub fn package_digest(&self) -> &PackageDigest;
    pub fn generation(&self) -> PluginGeneration;
    pub fn grants(&self) -> &PermissionGrants;
    pub fn set_project(&self, project: Option<ProjectScope>);
    pub fn project(&self) -> Option<ProjectScope>;
    pub fn issue_node(&self, binding: NodeBinding) -> Result<NodeLease, PluginError>;
    pub fn issue_media(&self, binding: MediaBinding) -> Result<MediaHandle, PluginError>;
    pub fn resolve_node(&self, lease: &NodeLease) -> Result<NodeBinding, PluginError>;
    pub fn resolve_media(&self, handle: &MediaHandle) -> Result<MediaBinding, PluginError>;
    pub fn revoke_node(&self, lease: &NodeLease);
    pub fn revoke_all(&self);
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
}
```

`set_project` bounds node leases to one project epoch and drops leases from another project. `issue_node` and `issue_media` return `plugins.resource_limit` at 4096 entries; `resolve_node` and `resolve_media` return `plugins.stale_handle` for unknown, expired, revoked or generation-mismatched tokens.

```rust
pub struct PluginManifest { }
impl PluginManifest {
    pub fn schema_version(&self) -> u32;
    pub fn id(&self) -> &PluginId;
    pub fn name(&self) -> &str;
    pub fn version(&self) -> &semver::Version;
    pub fn world(&self) -> PluginWorld;
    pub fn wit_version(&self) -> &semver::Version;
    pub fn permissions(&self) -> &PermissionSet;
    pub fn contributions(&self) -> &Contributions;
    pub fn config_fields(&self) -> &BTreeMap<String, ConfigField>;
}

pub struct InspectedPackage { }
impl InspectedPackage {
    pub fn manifest(&self) -> &PluginManifest;
    pub fn digest(&self) -> &PackageDigest;
    pub fn archive_bytes(&self) -> u64;
    pub fn unpacked_bytes(&self) -> u64;
    pub fn entry_count(&self) -> usize;
    pub fn abi_checked(&self) -> bool;
}

pub struct PluginSummary { }
impl PluginSummary {
    pub fn manifest(&self) -> &PluginManifest;
    pub fn digest(&self) -> &PackageDigest;
    pub fn generation(&self) -> PluginGeneration;
    pub fn state(&self) -> PluginState;
}
```

`PluginManifest::builder(schema_version, id, name, version, world, wit_version)` returns a builder with `with_permissions`, `with_contributions`, `with_config_fields` and `build`. `PluginId::parse` accepts 3–96 byte lowercase dotted identifiers with at least two segments; `PackageDigest::parse_hex` and `to_hex` use 64 hexadecimal characters. `PluginWorld::parse` accepts `interactive-plugin`, `media-provider-plugin` and `browser-plugin`.

```rust
pub enum PluginWorld { Interactive, MediaProvider, Browser }
pub enum PluginMediaType { Image, Video, Audio }
pub enum PluginState { Pending, Active, Draining, Disabled, Faulted }
pub enum PluginErrorCode {
    InvalidPackage,
    IncompatibleVersion,
    NotNewer,
    PermissionDenied,
    CapabilityUnavailable,
    ResourceLimit,
    Trap,
    Timeout,
    Cancelled,
    LegacyUnsupported,
    InvalidUi,
    StaleHandle,
    ConfigConflict,
}

impl PluginErrorCode {
    pub fn as_str(self) -> &'static str;
    pub fn error_code(self) -> ErrorCode;
    pub fn from_stable_str(value: &str) -> Option<Self>;
}
```

```rust
pub fn parse_manifest(toml: &str) -> Result<PluginManifest, PluginError>;
pub fn require_newer_version(current: &str, incoming: &str) -> Result<(), PluginError>;
pub fn validate_config_json(manifest: &PluginManifest, json: &str) -> Result<String, PluginError>;
pub fn merge_config_json(
    manifest: &PluginManifest,
    stored: Option<&str>,
    incoming: &str,
) -> Result<String, PluginError>;
pub fn validate_localization(
    manifest: &PluginManifest,
    localization: &Localization,
) -> Result<(), PluginError>;
pub fn parse_localization(
    locale: &str,
    bytes: &[u8],
) -> Result<BTreeMap<String, String>, PluginError>;
pub fn inspect_package(bytes: &[u8]) -> Result<InspectedPackage, PluginError>;
```

`require_newer_version` compares SemVer precedence and returns `plugins.not_newer` unless the incoming version is strictly greater. `validate_config_json` rejects unknown incoming keys, missing required fields and type mismatches with `plugins.invalid_package`, and fills defaults. `merge_config_json` re-applies the same checks while preserving unknown stored keys. `VerifiedPackage::{parse, manifest, digest, wasm, locale_json, asset, localization}` exposes the validated archive to `inspect` and `load`.

```rust
pub struct UiTree { }
impl UiTree {
    pub fn parse(json: &str) -> Result<Self, PluginError>;
    pub fn root(&self) -> &UiNode;
    pub fn node(&self, id: &UiId) -> Option<&UiNode>;
    pub fn node_count(&self) -> usize;
    pub fn depth(&self) -> usize;
}

pub struct UiNode { }
impl UiNode {
    pub fn id(&self) -> &UiId;
    pub fn label_key(&self) -> Option<&str>;
    pub fn a11y_key(&self) -> Option<&str>;
    pub fn content(&self) -> &UiContent;
}

#[non_exhaustive]
pub enum UiContent {
    Column { spacing: UiSpacing, alignment: UiAlignment, children: Vec<UiNode> },
    Row { spacing: UiSpacing, alignment: UiAlignment, children: Vec<UiNode> },
    Heading,
    Text,
    Divider,
    Badge { tone: UiTone },
    Callout { tone: UiTone },
    Button { variant: UiButtonVariant, disabled: bool },
    Switch { value: bool, disabled: bool },
    TextInput { value: String, disabled: bool, placeholder_key: Option<String> },
    Progress { value: Option<f64> },
}

pub struct UiEvent { }
impl UiEvent {
    pub fn new(revision: u64, id: UiId, kind: UiEventKind, value: UiEventValue) -> Self;
    pub fn revision(&self) -> u64;
    pub fn id(&self) -> &UiId;
    pub fn kind(&self) -> UiEventKind;
    pub fn value(&self) -> &UiEventValue;
    pub fn validate(&self, tree: &UiTree) -> Result<(), PluginError>;
}

pub struct UiSnapshot { }
impl UiSnapshot {
    pub fn new(revision: u64, tree: UiTree) -> Self;
    pub fn revision(&self) -> u64;
    pub fn tree(&self) -> &UiTree;
}
```

`UiId::parse` rejects empty and over-64-character IDs. `UiEventKind` is `Click` or `Commit`; `UiEventValue` is `Null`, `Bool(bool)` or `Text(String)`. `UiContent` is `#[non_exhaustive]`; adding a component is an additive change to the WIT version and the host parser.

```rust
pub const MAX_UI_JSON_BYTES: usize = 256 * 1024;
pub const MAX_UI_NODES: usize = 512;
pub const MAX_UI_DEPTH: usize = 16;
pub const MAX_UI_STRING_CHARS: usize = 4096;
pub const MAX_UI_ID_CHARS: usize = 64;
```

The remaining public data carriers are plain values with private fields and accessors: `ProjectScope`, `NodeBinding`, `MediaBinding`, `NodeReference`, `NodeInput`, `ConfigSnapshot` (`ConfigDocument`), `CallContext`, `CallPurpose`, `NodeActionInput`, `NodeLease`, `MediaHandle`, `TabLease`, `CaptureLease`, `DownloadHandle`, `HostEvent`, `DownloadReady`, `ConfigField`, `ConfigFieldType`, `ConfigValue`, `PermissionSet`, `PermissionGrants`, `PermissionLine`, `Contributions`, `NodeActionContribution`, `MediaProviderContribution`, `Localization`, and the provider values `ProviderBinding`, `ProviderCatalog`, `LegacyMapping`, `ProviderReference`, `ProviderGenerateRequest`, `ProviderTaskData`, `ProviderArtifact`, `ProviderSubmission`, `ProviderPoll`, `ProviderCancelOutcome`, `ProviderPriceRequest`. `PermissionSet` and `PermissionGrants` expose builders and getters for each permission, and `PermissionLine` / `canonical_permissions()` define the stable approved string list.

```rust
pub enum PluginHttpMethod { Get, Post, Put, Patch, Delete }

pub struct PluginHttpRequest { }
impl PluginHttpRequest {
    pub fn new(method: PluginHttpMethod, url: impl Into<String>) -> Self;
    pub fn with_header(self, name: &str, value: &str) -> Result<Self, PluginError>;
    pub fn with_body(self, body: Vec<u8>) -> Self;
    pub fn with_bound_auth(self, enabled: bool) -> Self;
    pub fn method(&self) -> PluginHttpMethod;
    pub fn url(&self) -> &str;
    pub fn headers(&self) -> &[(String, String)];
    pub fn body(&self) -> &[u8];
    pub fn uses_bound_auth(&self) -> bool;
}

pub struct PluginHttpResponse { }
impl PluginHttpResponse {
    pub fn new(status: u16, headers: Vec<(String, String)>, body: Vec<u8>) -> Self;
    pub fn status(&self) -> u16;
    pub fn headers(&self) -> &[(String, String)];
    pub fn body(&self) -> &[u8];
}

pub struct CallContext { }
impl CallContext {
    pub fn plugin(&self) -> &PluginId;
    pub fn digest(&self) -> &PackageDigest;
    pub fn generation(&self) -> PluginGeneration;
    pub fn purpose(&self) -> CallPurpose;
    pub fn deadline(&self) -> Instant;
    pub fn cancellation(&self) -> &CancellationToken;
    pub fn remaining(&self) -> Duration;
    pub fn check(&self) -> Result<(), PluginError>;
}
```

`CallPurpose` distinguishes `Activate`, `Deactivate`, `RenderSettings`, `SettingsEvent`, `NodeAction`, `ProviderBind`, `ProviderGenerate`, `ProviderResume`, `ProviderCancel`, `ProviderPrice` and `ProviderBalance`. `CallContext::check` returns `plugins.cancelled` or `plugins.timeout` when the token is set or the deadline has passed.

### Required ports

| Port | Implemented by | Purpose |
|---|---|---|
| `HostServices` | `app` (`crates/app/src/adapters/plugin_host.rs::AppPluginHost`); tests use a fake recording host | configuration reads and writes, node input and status, and HTTP egress. Every method receives the active `CallContext` with its deadline and cancellation token; `app` checks live grants, the live project and canvas revisions, and the plugin HTTP policy |
| `PluginStorage` | `app` (`crates/app/src/adapters/plugin_host.rs::DataPluginStorage` over `workspace`); tests use an in-memory store | registry blob read/write with expected revision, package create/read/delete, config read/write/delete with expected revision, and retained data for install and uninstall |

```rust
pub trait HostServices: Send + Sync {
    fn get_config(&self, call: &CallContext) -> HostFuture<'_, ConfigSnapshot>;
    fn set_config(
        &self,
        call: &CallContext,
        expected_revision: String,
        json: String,
    ) -> HostFuture<'_, ConfigSnapshot>;
    fn read_node_input(&self, call: &CallContext, node: &NodeBinding) -> HostFuture<'_, NodeInput>;
    fn set_node_status(
        &self,
        call: &CallContext,
        node: &NodeBinding,
        label_key: String,
        cancellable: bool,
    ) -> HostFuture<'_, ()>;
    fn clear_node_status(&self, call: &CallContext, node: &NodeBinding) -> HostFuture<'_, ()>;
    fn http_send(
        &self,
        call: &CallContext,
        request: PluginHttpRequest,
    ) -> HostFuture<'_, PluginHttpResponse>;
    fn convert_audio(
        &self,
        call: &CallContext,
        bytes: Vec<u8>,
        format: PluginAudioFormat,
        sample_rate: Option<u32>,
        bitrate_kbps: Option<u16>,
    ) -> HostFuture<'_, Vec<u8>>;
}

pub trait PluginStorage: Send + Sync {
    fn read_registry<'a>(
        &'a self,
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, Option<PluginRegistryBlob>>;
    fn write_registry<'a>(
        &'a self,
        bytes: &'a [u8],
        expected: Option<&'a str>,
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, String>;
    fn read_package<'a>(
        &'a self,
        plugin: &'a PluginId,
        digest: &'a PackageDigest,
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, Option<Vec<u8>>>;
    fn create_package<'a>(
        &'a self,
        plugin: &'a PluginId,
        digest: &'a PackageDigest,
        bytes: &'a [u8],
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, ()>;
    fn delete_package<'a>(
        &'a self,
        plugin: &'a PluginId,
        digest: &'a PackageDigest,
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, ()>;
    fn retained_data<'a>(
        &'a self,
        plugin: &'a PluginId,
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, RetainedPluginData>;
    fn read_config<'a>(
        &'a self,
        plugin: &'a PluginId,
        digest: &'a PackageDigest,
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, Option<ConfigDocument>>;
    fn write_config<'a>(
        &'a self,
        plugin: &'a PluginId,
        digest: &'a PackageDigest,
        expected: Option<&'a str>,
        json: &'a str,
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, ConfigDocument>;
    fn delete_config<'a>(
        &'a self,
        plugin: &'a PluginId,
        digest: &'a PackageDigest,
        cancel: &'a CancellationToken,
    ) -> PluginFuture<'a, ()>;
}
```

`PluginFuture` and `HostFuture` are boxed `Send` futures returning `Result<T, PluginError>`. `HostServices::get_config` is allowed during activation; `set_config`, `http_send`, `read_node_input`, `set_node_status` and `clear_node_status` reject activation with `plugins.permission_denied`. `PluginHttpRequest` carries a byte body only; a guest multipart HTTP body returns `plugins.capability_unavailable` until a bounded streaming multipart host path exists. `convert_audio` is available only during `generate` and `resume`; it accepts 1 byte to 32 MiB of RIFF/WAVE input, rejects a format other than MP3 and out-of-range sample rates or bitrates with `plugins.permission_denied`, and returns `plugins.capability_unavailable` when FFmpeg or the MP3 encoder is unavailable. Storage conflicts return `plugins.config_conflict` for a config revision and `plugins.stale_handle` for a registry revision, or the corresponding storage error.

### Events and errors

`PluginError` carries a `PluginErrorCode`, an `is_retryable` flag (default `false`; no plugin error is marked retryable), and an optional `detail_key` that the runtime forwards to a guest only when the package's `en` dictionary contains it. `From<PluginError> for AppError` preserves the code, retryability and detail key.

```rust
pub struct PluginError { }
impl PluginError {
    pub fn new(code: PluginErrorCode) -> Self;
    pub fn retryable(self, retryable: bool) -> Self;
    pub fn with_detail_key(self, key: impl Into<String>) -> Self;
    pub fn code(&self) -> PluginErrorCode;
    pub fn is_retryable(&self) -> bool;
    pub fn detail_key(&self) -> Option<&str>;
}
```

| Code | Returned when |
|---|---|
| `plugins.invalid_package` | The archive, manifest, component header, config document or localization is malformed, an unknown entry or key appears, or a required field is missing |
| `plugins.incompatible_version` | `wit_version` is not `1.0.0`, or `1.1.0` or `1.2.0` on a media provider, or the component's imports/exports do not match the selected world |
| `plugins.not_newer` | An upgrade does not raise SemVer precedence, or the same version arrives with a different digest |
| `plugins.permission_denied` | A host import, HTTP origin, provider ID, node action or status label is not declared or not granted, or is used outside the call purpose that permits it |
| `plugins.capability_unavailable` | The world cannot be activated (browser), the contribution is absent (settings page, provider), the engine or linker cannot be built, or storage is unavailable |
| `plugins.resource_limit` | The package or an unpacked entry exceeds a limit, the queue, store, scope or memory budget is exhausted, or fuel runs out |
| `plugins.trap` | The guest trapped, or it returned a failure code outside the stable allowlist |
| `plugins.timeout` | A call or activation exceeded its deadline |
| `plugins.cancelled` | The caller cancelled, the generation was drained, or the actor stopped |
| `plugins.legacy_unsupported` | A legacy script plugin was found; `app` returns this for read-only inventory entries |
| `plugins.invalid_ui` | The settings JSON, a component field or an event violates the schema |
| `plugins.stale_handle` | The generation, token, project epoch or event revision is no longer current, or a registry revision conflicts |
| `plugins.config_conflict` | A configuration write used a revision that no longer matches the stored file |

Guest `failure` codes are accepted either as a full stable code or as the suffix after `plugins.`; an unknown code becomes `plugins.trap`. Host failures delivered to guests use the stable code string and a `detail_key` only when the package dictionary contains that key.

`HostEvent` has `NodeCancelled(NodeLease)`, `DownloadCompleted(DownloadReady)` and `BrowserClosed`. `app` uses `NodeCancelled` when a node action is revoked; the other variants are part of the frozen browser/download interface and have no producer until that feature is wired. `UiEvent` is the only guest-facing UI event; installation, enablement, settings and node-status changes are published by `app` as `AppEvent::PluginsChanged`, `AppEvent::PluginSettingsChanged` and `AppEvent::PluginNodeStatusChanged`.

### Data format

**Package.** An `.ofplugin` file is a ZIP archive with exactly one root `plugin.toml` and one root `plugin.wasm`, plus optional `i18n/<locale>.json` and `assets/` entries. No other entry is accepted.

| Item | Rule |
|---|---|
| Archive size | At most 20 MiB |
| Unpacked size | At most 20 MiB in total; each entry's declared and actual size must match |
| Entries | At most 2000 |
| Compression | Stored or Deflated only |
| Paths | UTF-8, at most 1024 bytes, depth at most 32, segments at most 255 bytes; no absolute paths, drive letters, backslashes, empty or dot segments, trailing dots or spaces, reserved device names, or case/NFC collisions; no file/directory prefix conflicts |
| Rejected archives | ZIP64, multi-volume, encrypted entries, symlinks and special files, duplicate names, overlapping byte ranges, local-header/central-directory mismatches and bad CRCs |
| `plugin.toml` | UTF-8, at most 64 KiB |
| `plugin.wasm` | A Component Model binary (magic `\0asm`, version `0x0d 0x00 0x01 0x00`), not a core module; an activatable component imports only the host interfaces declared by its world, with no WASI imports |
| `i18n/<locale>.json` | At most 256 KiB per file; a JSON object of strings; keys at most 128 characters and values at most 4096 characters; one file per locale; `en` is mandatory |
| `assets/` | Arbitrary files under `assets/`; directories are allowed only for `i18n` and `assets` |

The package digest is the SHA-256 of the complete archive bytes and is stored as 64 lowercase hexadecimal characters.

**Manifest.** `plugin.toml` has schema version 1 and rejects unknown fields.

| Key | Rule |
|---|---|
| `schema_version` | Must be `1` |
| `id` | 3–96 bytes, at least two lowercase dotted segments; each segment starts with a letter and contains letters, digits or interior hyphens |
| `name` | 1–128 characters, no control characters |
| `version` | SemVer; upgrades must strictly raise precedence |
| `world` | `interactive-plugin`, `media-provider-plugin` or `browser-plugin` |
| `wit_version` | Must be `1.0.0` |
| `[permissions]` | `network_origins`, `node_read`, `node_status`, `node_output`, `browser_control_origins`, `browser_external_origins`, `browser_signin_origins`, `browser_attach`, `browser_capture`, `loopback`; defaults empty or `false`; origins are canonical HTTPS origins whose host is a DNS name containing a dot and is not `localhost`, a `.local` name or an IP literal; the port must be the default; `loopback` is accepted only for 1.2.0 media packages |
| `[contributions]` | `settings_page`, `[[contributions.node_actions]]` with unique `id`, `label_key` and non-empty `node_types` (`image`, `video`, `audio`), and `[[contributions.media_providers]]` with unique `id` |
| `[config.fields.<key>]` | `type` is `string`, `boolean` or `integer`; optional `default` and `required`; keys at most 64 bytes; strings at most 4 KiB; config objects at most 64 KiB |

`interactive-plugin` and `browser-plugin` accept settings pages and node actions but no media providers. `media-provider-plugin` requires at least one media provider, no settings page and no node actions. Every static node-action `label_key` must exist in the `en` dictionary.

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

**Data layout.** `app` owns the files and writes them through `workspace` with owner-only permissions and atomic replacement. The root is the application data directory.

| Path | Content |
|---|---|
| `plugins/packages/<id>/<digest>.ofplugin` | Immutable package bytes, created exclusively; the directory segment is the plugin ID, escaped as `~` followed by its hex bytes when the ID is not a valid workspace path segment. Unreferenced packages are swept at startup after the registry is read |
| `plugins/registry.json` | Install registry; reads are capped at 4 MiB |
| `plugins/config/<id>/<digest>.json` | Plain configuration bound to one package digest; at most 64 KiB |

`registry.json` is a JSON object with `schema_version` `1`, a `plugins` array and preserved unknown fields. Each array entry has `id`, `active_digest` (the 64-hex digest), `version`, `enabled`, `approved_permissions` (the same field names as `[permissions]`), `installed_at_ms`, `config_bound`, and preserved unknown fields. Entries are sorted by ID and the document is written as pretty JSON with a trailing newline. Registry writes use the workspace entry revision as a compare-and-swap value; a mismatch returns `plugins.stale_handle`.

A configuration document is a JSON object validated against the package's `[config.fields]`. Unknown incoming keys, missing required fields, type mismatches and values over the limits return `plugins.invalid_package`; unknown stored keys survive a merge. Writes use the stored revision as a compare-and-swap value and return `plugins.config_conflict` on mismatch. Configuration is retained for a digest after the plugin is disabled or uninstalled and is rebound only by an explicit install confirmation. Package, registry and configuration deletion runs only after `app` records an explicit user approval; `PluginStorage::delete_package` and `delete_config` are called under that approval.

Legacy settings remain outside these files: `app` preserves `nodeConfigs`, `toolConfigs`, `extConfigs`, `pluginInstalledAt`, `disabledSkills`, `settings.general.nodeMenu` and unknown fields in `settings.json`. The kernel never reads or rewrites global settings.

### Concurrency and threading

`PluginHost` is `Send + Sync` and may be shared across threads. Each generation runs one actor task on the runtime supplied to `HostConfig`; the actor owns its `Store` exclusively, receives commands on a bounded `mpsc` channel and replies through `oneshot` channels. Calls on one generation are serialized; different generations run independently. `load` compiles on a blocking worker with one concurrent compile and a digest-keyed cache; `inspect` compiles synchronously in the caller. `PluginHandle`, `ProviderHandle`, `PluginScope` and `PluginError` are `Clone`; `PluginHost` calls are `async` except `new`, `inspect`, `active` and `list`.

The host holds short standard-library locks only for the generation table and the compiled-component cache. It never holds a lock across an `await` or a guest call. The scope uses a short mutex to issue, resolve and revoke tokens; expiry is checked on every access. Cancellation is signalled through `CancellationToken` and per-call deadlines; the actor's select loop, guest-call race and host imports all observe the same token.

### Stability

WIT is versioned by package: `openflow:plugin@1.0.0` for every world, `openflow:plugin@1.1.0` and `openflow:plugin@1.2.0` for media providers only, selected by the manifest `wit_version`. The host rejects any other combination with `plugins.incompatible_version`. Within a version, adding a component type, error code or manifest field is additive; changing an interface signature, record field, enum variant or world export requires a new WIT version and a host update. The manifest schema is version 1; adding an optional field is additive, while removing or renaming a field requires a schema bump. `PluginErrorCode` values are stable strings and are part of the `AppError` contract.

## Requirements on other modules

- `app` implements `HostServices` and `PluginStorage`, constructs `HostConfig` from the application runtime, keeps a single `PluginCoordinator`, calls `inspect` before installing, stores the digest-bound package and registry through `workspace`, loads enabled plugins after project restore, and unloads every generation on shutdown. It owns the install ticket, permission confirmation, generation publication, the read-only legacy inventory and `AppEvent` delivery. It keeps the scope as the only lease table; `PluginScope` tokens are the node and media capabilities.
- `ui` renders `UiSnapshot`/`UiTree` through the `app`-re-exported types, maps style enums to theme tokens, assigns stable element IDs from `UiId`, sends `UiEvent` for the last rendered revision only, and localizes error codes through `error.<code>` and labels through the package dictionaries. It never constructs arbitrary styles or raw JSON.
- `providers` consumes `ProviderHandle` and maps `ProviderCatalog`, `ProviderGenerateRequest`, `ProviderTaskData`, `ProviderArtifact`, `ProviderSubmission`, `ProviderPoll` and `ProviderCancelOutcome` to its domain types. It validates schemas, credentials and recovery evidence; the kernel keeps provider payloads opaque.
- `agent` owns skills, teams and built-in tools; no world exposes a third-party Agent tool, and the kernel never installs skill or team packages.
- `workspace` provides atomic, revision-checked and owner-only storage for `PluginStorage`; `connectors` provides the direct HTTP transport behind `HostServices::http_send`.
- Logging: the kernel logs actor stop, deactivation overrun and fuel-reset failures, including the plugin ID and generation where available. It never logs guest arguments, return values, URLs, paths, credentials or UI text.

## Acceptance and testing

Integration tests live in `crates/plugins/tests/`; `crates/plugins/src/test_support.rs` builds offline fixtures from WAT and a raw ZIP builder, enabled by the `test-support` feature. No test needs a GPU, network access or a platform-specific service.

- **Package and manifest**: valid packages for both activatable worlds, digest stability, exactly one manifest and component, path traversal, absolute and drive-letter names, backslashes, symlinks and special files, duplicate and case/NFC-colliding names, file/directory prefix conflicts, reserved device names, per-entry and cumulative expansion limits, entry count, header/central-directory mismatch, bad CRC, unsupported compression, core module instead of a component, unknown root entries, bounded assets and locales. Manifest schema, unknown keys, IDs, versions, worlds, unique contribution IDs, node actions, provider declarations, config field types and the English label requirement.
- **Inspection and loading**: both worlds pass ABI pre-instantiation; unknown imports, missing or mistyped exports and core modules are rejected; the browser world is inspected with `abi_checked = false` and refuses to load; `load`, `active`, `list`, `unload` and `unload_generation` publish and retire generations correctly.
- **Calls**: settings render and event round trips, stale revisions, node actions, node status keys, and provider bind/generate/resume/cancel/price/balance against a fake host. The 1.2.0 media fixture proves `deferred` mapping, preserved provider domain codes, and resume from a checkpointed remote id; a 1.2.0 fixture with a slow host import proves the long generate pool and its timeout.
- **Permissions**: undeclared and ungranted host calls, activation-time config writes, node input/status outside a node action, status labels absent from the dictionary, and `loopback` on a non-1.2.0 media package are rejected; the HTTP origin, exact-port loopback and bound-auth policies are covered by `app`'s plugin HTTP adapter tests.
- **Resource limits and isolation**: fuel exhaustion, memory growth refusal, table growth refusal, queue overflow, activation and call timeouts, cancellation while queued and in flight, a hanging host import, and a faulted generation not affecting a healthy one.
- **Scopes**: lease expiry, revocation on unload, cross-project and stale-generation tokens, and the 4096-entry cap.
- **Declarative UI**: every component type and default, unknown keys and components, duplicate IDs and JSON keys, node/depth/string limits, required labels and a11y keys, one primary button, progress bounds, event kind/value validation and localization fallback.
- **Legacy content**: `app` reports `.umd.js`, `.tool.js` and `.ext.js` read-only with `.disabled` markers and `plugins.legacy_unsupported`; the kernel never executes them. Skill and team installation remains in the Agent catalogs and is outside this crate's tests.
- **Logging**: no guest argument, return value, URL, path or credential reaches `info` or above.

## Open questions

- **Node and extension worlds** (owner): custom node rendering and document extensions stay outside the three worlds. Opening them requires a declarative node-rendering interface and a decision on which built-in node types remain host-owned; the recommendation is to keep the built-in node types host-owned and expand only settings, node actions and providers first.
- **Browser world activation** (owner): `browser-plugin` is frozen but has no host and cannot load. Activation depends on the managed-browser validation gate in the Google Flow proposal; the alternative is to remove the world until the gate clears.
- **Package signing and remote distribution** (owner): packages are trusted by user-selected bytes and a SHA-256 digest. Signing and a marketplace need a key policy and a revocation path; the recommendation is to keep local selection as the only trust root until remote distribution exists.
- **Skill and team packaging** (owner): those formats remain with the Agent catalogs. If skills or teams later need the plugin permission model, their manifest and archive rules must be decided there rather than added to `.ofplugin`.
