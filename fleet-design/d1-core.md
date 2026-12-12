Summary: I read the four proposal documents, the three AGENTS files, the plugins module design, and the current `crates/plugins`, `crates/app`, `crates/workspace`, `crates/connectors`, `crates/providers`, `crates/ui` sources, then froze the Sprint A package/manifest/WIT/runtime/scope/UI contracts and split A1-A4 into seven tasks with disjoint file ownership across six waves. The central findings are that `crates/plugins` is genuinely empty, `Cargo.lock` has no Wasmtime, the module document still describes four old worlds and a synchronous API that Sprint A cannot implement, and the only reliable offline test path is checked-in precompiled components plus in-test WAT and ZIP construction because no wasm32 target is available on the build host. Left for others: D2 must compile-confirm the Wasmtime 48.0.11 feature/API details and regenerate the three checked-in guest components, and D3/D4 must reconcile their app/UI work against the exact signatures and ElementIds below.

# Openflow Plugin System Sprint A: Implementation Design (A1-A4)

## 0. Baseline and proposal/code disagreements

Baseline: `origin/fleet/plugin-a/base` at `953e937f2c054e8778fd5e66cce025e7e4c1fa41`. No files changed, no builds run.

1. `docs/architecture/modules/plugins.md` "Plugin worlds" defines `node`, `tool`, `ext`, `provider`; `01-plugin-kernel.md` freezes `interactive-plugin`, `media-provider-plugin`, `browser-plugin`. There is no existing WIT or executable plugin code, so nothing breaks. Resolution: implement the three proposal worlds; T7 rewrites that section.
2. `plugins.md` contract says `PluginHost::inspect(&self, package: &[u8]) -> Result<PluginManifest, PluginError>`, synchronous `load(&self, package: Vec<u8>, grants) -> PluginHandle`, `unload(&self, id)`, `PluginKind { Node, Tool, Extension, Provider, Skill, Team }`, and a `render/handle_event/run/call_tool` handle API. Sprint A needs digest/permission preview data, compilation and activation budgets, and typed settings/node-action/provider calls. Resolution: `inspect` returns `InspectedPackage` (manifest + digest + limits), `load`/`unload` are `async`, `PluginKind` is replaced by `PluginWorld` plus `Contributions`, and the handle API is the typed set in section 3. T7 records the new contract.
3. `plugins.md` says `plugins` owns skill packages and `read_skill_package`. Current `crates/app/src/adapters/skill_catalog.rs` and `agent` own skill/team content, and no skill code exists in `plugins`. Resolution: Sprint A does not move skills; A3 adds only the read-only legacy JavaScript inventory in `app`, and skill installation stays where it is.
4. `plugins.md` says `plugins` owns `normalize_node_menu` / `resolve_node_menu` / `serialize_node_menu`. No Rust implementation and no Sprint A consumer exist; the legacy code is `master:apps/server/src/lib/nodeMenu.ts`. Resolution: out of Sprint A scope, deferred with the legacy migration; A3 preserves the raw settings keys only.
5. `01-plugin-kernel.md` says replace `AppHandle::plugin_http_request` because it has a fixed 30 s timeout, fresh cancellation token and caller-supplied host list. Current `crates/app/src/adapters/plugin_http.rs` is exactly that; only `crates/app/tests/connectors_tools.rs` calls it. Resolution: T5 replaces it with a host-constructed `PluginHttpCall` (deadline, cancellation, live grants) and updates those tests.
6. `crates/ui/src/plugin_ui.rs` currently exposes `validate_and_render_ui_tree(&serde_json::Value, ...)` and counts every JSON scalar/object as a node. `01-plugin-kernel.md` requires a strongly typed tree re-exported by `app`, limits of 256 KiB raw / 512 nodes / depth 16 / 4 KiB strings, and no rendering of unvalidated JSON. There are no other callers. Resolution: delete the stub API; validation moves to `plugins::ui_schema`; `ui::plugin_ui` renders `app::UiTree`.
7. `crates/ui/src/home/plugins.rs::PluginsView` and `crates/ui/src/settings/shell_and_general.rs::render_plugins` both render "unavailable". Resolution: T6 replaces both with the A4 screens in section 5.
8. `01-plugin-kernel.md` A1 says "reuse the exact ZIP version and minimal feature set from `crates/connectors/Cargo.toml` and `crates/workspace/Cargo.toml`". Both pin `zip = 9.9.0`, `default-features = false`, `features = ["deflate-flate2-zlib-rs"]`. Confirmed from the local registry. Resolution: use the same spec.
9. `Cargo.lock` has `semver 1.0.28`, `sha2 0.10.9` and `0.11.3`, `wit-bindgen 0.57.1` (transitive through `wasip2`), but no `wasmtime`, `wat`, `wasmparser` or `wasm-tools`. Resolution: pin `semver = 1.0.28`, `sha2 = 0.11.3` (the version `connectors` and `workspace` use), and add Wasmtime; `wit-bindgen` is not a host dependency, it is only used by the fixture-generation script.
10. `02-custom-media-provider.md` describes `assemble_media_registry`, `WasmMediaProvider`, `hydrate_media_settings`, `compute_connection_revision` and `PlatformPorts::semantic_media_provider` wiring. Current `crates/app/src/adapters/media_provider_plugin.rs` has no Wasm plugin assembly and `PlatformPorts` has a single `semantic_media_provider`. Sprint A only freezes the WIT and exposes raw provider calls. Resolution: A2 runtime provides `ProviderHandle`; no app-side provider registration in Sprint A; Sprint B adds `WasmMediaProvider`.
11. `02-custom-media-provider.md` says `ProviderTaskData.remote_id` is optional. Current `crates/providers/src/contracts.rs::ProviderTaskData` has `pub remote_id: Option<String>`. No conflict.
12. `plugins.md` says `PluginStorage` is implemented by `app` through `workspace`; `crates/plugins` has no such trait and `crates/app` has no `plugins` dependency. Resolution: define the port in `plugins::contracts` and implement it in `plugins_runtime.rs`; `app` gains `plugins.workspace = true`.
13. `01-plugin-kernel.md` claims `Config::async_support` is a deprecated no-op in 48.0.11. I could not read the crate source locally. Resolution: never call it; D2 confirms and the design avoids the symbol entirely.
14. `01-plugin-kernel.md` says the `browser-plugin` world has no activatable host in Sprint A. Resolution: `inspect` accepts the world and reports `abi_checked = false`; `load` returns `plugins.capability_unavailable`; no `host-browser` linker is built.
15. `crates/workspace/src/archive.rs::ArchiveLimits` defaults to 512 MiB / 20,000 entries and is for project archives. Proposal caps plugin packages at 20 MiB / 2,000 entries. Resolution: `plugins::package` owns its own constants; `ArchiveLimits` is not reused.
16. `crates/ui/src/state/app_state.rs::apply_event` has a wildcard arm, so new `AppEvent` variants compile without touching every match. `AppEvent` is `#[non_exhaustive]`. No conflict.
17. `crates/app/src/startup.rs` currently restores the last project before returning `App`. The proposal startup order reads settings, restores the project, then assembles plugins. Resolution: construct `PluginService` inside `Shared` before project restore, call `initialize` after project restore and before `App::start` returns.
18. `crates/ui/src/shell/root.rs` constructs `PluginsView::new(window, cx)` without app state and caches the entity. T6 must change that constructor call; the file is not named in the A4 table but is required.

## 1. Dependencies

### 1.1 Root `Cargo.toml`

Add to `[workspace.dependencies]`:

```toml
plugins = { path = "crates/plugins" }
wasmtime = { version = "=48.0.11", default-features = false, features = ["component-model", "async", "cranelift", "runtime", "std"] }
zip = { version = "=9.9.0", default-features = false, features = ["deflate-flate2-zlib-rs"] }
semver = "=1.0.28"
sha2 = "=0.11.3"
```

`serde`, `serde_json`, `toml`, `url`, `unicode-normalization` and `uuid` already exist in `[workspace.dependencies]`; do not add duplicates. `toml` is already `default-features = false, features = ["std", "serde", "parse"]`; use it unchanged. `uuid` is `{ version = "1", features = ["v7"] }`; the plugins crate adds `features = ["v4"]` locally.

Do not add `wasmtime-wasi`, `wit-component`, `wasm-tools`, `wasmparser` or `wit-bindgen` to any Cargo manifest. Sprint A admits no WASI imports, the host does not compile WIT text, and `bindgen!` already embeds `wit-parser` through `wasmtime-component-macro`.

`Cargo.lock` is owned by T1 and regenerated by the integration tester with a normal `cargo check -p plugins`; do not run workspace-wide `cargo update`. Wasmtime 48.0.11 requires Rust 1.95, which the current `rust-toolchain.toml` `stable` channel must satisfy; D2 confirms.

### 1.2 `crates/plugins/Cargo.toml`

```toml
[package]
name = "plugins"
version.workspace = true
edition.workspace = true
license.workspace = true
publish.workspace = true

[lib]
path = "src/plugins.rs"

[features]
test-support = []

[dependencies]
logging.workspace = true
types.workspace = true
wasmtime.workspace = true
serde.workspace = true
serde_json.workspace = true
toml.workspace = true
semver.workspace = true
sha2.workspace = true
zip.workspace = true
url.workspace = true
unicode-normalization.workspace = true
uuid = { workspace = true, features = ["v4"] }
tokio = { workspace = true }
futures = "0.3"

[dev-dependencies]
tokio = { version = "1", features = ["macros", "rt-multi-thread", "time", "sync", "test-util"] }
tempfile = "3"
wat = "=1.248.0"
```

`futures` resolves to the already-locked `futures 0.3.x`. `wat 1.248.0` exists on crates.io with the `component-model` default feature; it is used only to parse negative-fixture WAT. If D2 finds that `wat` is unnecessary because Wasmtime's `wat` feature is enabled, keep `wat` anyway so `wasmtime` remains `default-features = false`.

### 1.3 Bindgen invocation

Put both in private modules inside `runtime.rs`, never public:

```rust
mod interactive_abi {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "interactive-plugin",
        imports: { default: async | trappable },
        exports: { default: async },
    });
}

mod media_abi {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "media-provider-plugin",
        imports: { default: async | trappable },
        exports: { default: async },
    });
}
```

Flags are exactly the 48.0.11 options documented on docs.rs: `async` makes host methods Rust `async` while WIT functions stay synchronous; `trappable` wraps host results in `wasmtime::Result`; `exports: { default: async }` makes generated `call_*` methods async and requires `instantiate_async` and async `call_*`. Do not use the old `async: true` top-level key, do not call `Config::async_support`, and do not enable `component-model-async` (that feature is for WIT-level async, streams and futures, which guests must not use).

Expected generated paths, to be confirmed by D2:
`interactive_abi::openflow::plugin::host_core::{Host, HostWithStore}`, `host_node`, `host_http`; `interactive_abi::exports::openflow::plugin::guest_lifecycle::Guest`, `guest_ui::Guest`, `guest_node_actions::Guest`; world struct `interactive_abi::InteractivePlugin` and `InteractivePluginPre`; world accessors such as `bindings.openflow_plugin_guest_lifecycle()` and `bindings.openflow_plugin_guest_ui()`. Same pattern for `media_abi`.

Linker construction, one linker per world because both worlds define the same WIT import names:

```rust
let mut interactive_linker = wasmtime::component::Linker::<StoreData>::new(&engine);
interactive_abi::InteractivePlugin::add_to_linker::<StoreData, wasmtime::component::HasSelf<StoreData>>(
    &mut interactive_linker,
    |data| data,
)?;
```

D2 must confirm whether `add_to_linker` or `add_to_linker_async` is the generated name in 48.0.11 when `imports: { default: async }`; the 48 docs example uses `add_to_linker` with `HasSelf<_>`.

### 1.4 ZIP, SemVer and SHA-256

`zip 9.9.0` provides every primitive the package validator needs: `ZipArchive::new`, `len`, `has_duplicate_names`, `has_overlapping_entries`, `validate_header_consistency`, `raw_zip64_extensible_data_sector`, `by_index_data`, `by_index_with_options(ZipReadOptions::new().enforce_header_consistency(true))`, and entry methods `name_raw`, `is_symlink`, `is_dir`, `encrypted`, `unix_mode`, `external_attributes`, `compression`, `size`, `compressed_size`, `crc32`. `crates/connectors/src/mcp_bundle.rs::read_archive` is the in-repo reference implementation for the same API generation; copy its structure, not its limits or manifest format.

`semver 1.0.28`: `Version::parse`, and `Ord` ignores build metadata, so a build-metadata-only change is not newer. `require_newer_version` compares `Version` precedence directly.

`sha2 0.11.3`: `use sha2::{Digest, Sha256}; Sha256::digest(bytes)`. `crates/workspace/src/archive.rs` and `crates/connectors/src/mcp_bundle.rs` already use this version/API.

### 1.5 Items not confirmed from the local lock or registry

D2 must verify all of these by compiling a temporary spike; none are in `Cargo.lock` or `~/.cargo/registry/src` on this host:

- exact generated trait and accessor names for named exported interfaces, and `add_to_linker` versus `add_to_linker_async`;
- whether `exports: { default: async }` requires `component-model-async` (feature metadata says `async` only; docs example says `instantiate_async` plus awaited `call_*`);
- `Config::async_support` deprecation and whether calling it produces a `-D warnings` error;
- `Config::max_wasm_stack`, `Store::limiter`, `Store::epoch_deadline_callback` + `UpdateDeadline`, `Store::fuel_async_yield_interval`, `Store::set_hostcall_fuel`, `Store::set_max_component_handles`;
- `Component::from_binary` error classes (core module versus invalid component) and whether `Component::component_type` exists for import/export introspection;
- the `wat` 1.248.0 component-text parser accepting the negative fixtures in section 2;
- `zip` multi-volume behavior and whether `raw_zip64_extensible_data_sector` alone detects every ZIP64 archive; add the EOCD disk-number scan described in section 3.3 regardless.

## 2. Offline test fixture strategy

No test may require the wasm32 target, network, Wasmtime's `wat` feature, or a running provider. Three fixture tiers cover everything.

### 2.1 Checked-in precompiled components

Commit tiny `.wasm` files under `crates/plugins/tests/fixtures/components/`:

| File | World | Behavior driven by fake config JSON |
| --- | --- | --- |
| `interactive_minimal.wasm` | `interactive-plugin` | `activate` returns Ok; `render-settings` returns a deterministic tree containing every component type; `on-settings-event` returns a tree with the committed value echoed in a text node; `invoke` calls `read-input`, sets status `example.running`, then clears it; `on-host-event` returns Ok |
| `interactive_limits.wasm` | `interactive-plugin` | In `render-settings`, reads `get-config` and branches: `"mode":"loop"` loops forever; `"mode":"grow"` grows memory in 1 MiB steps; `"mode":"trap"` traps; `"mode":"hang"` calls `host-http.send` and waits; default returns a minimal valid tree. `deactivate` optionally traps when config says `"deactivateTrap":true` |
| `media_minimal.wasm` | `media-provider-plugin` | `bind` returns a fixed two-model catalog and schemas; `generate` returns `pending` with `remote-id`; `resume` returns `waiting` on the first call and `completed` with one inline artifact on the second; `cancel` returns `cancelled`; `price` returns a fixed JSON string; `balance` returns a fixed JSON string |

Generation is explicit and is not part of any test:

```sh
crates/plugins/tests/fixtures/regenerate.sh
```

The script requires `wasm-tools 1.248.0`, `rustc` with `wasm32-unknown-unknown`, and network for the guest crates' first build. It builds `tests/fixtures/guests/<name>/` (standalone crates, `crate-type = ["cdylib"]`, `wit-bindgen = "=0.57.1"`, WIT path `../../../../wit`), runs `wasm-tools component new`, `wasm-tools validate`, and copies only the final component into `tests/fixtures/components/`. The guest sources and the script are committed; the build targets, `target/` and any intermediate core `.wasm` are ignored. Tests only `include_bytes!` the final components.

`plugins::test_support` (feature `test-support`, file `crates/plugins/src/test_support.rs`, T2-owned) exposes:

```rust
pub const INTERACTIVE_MINIMAL: &[u8];
pub const INTERACTIVE_LIMITS: &[u8];
pub const MEDIA_MINIMAL: &[u8];
```

`crates/app`'s `test-support` feature enables `plugins/test-support` so `TestAppHarness` and `ui_snapshot` can install the same bytes through the real app path without duplicating fixtures.

### 2.2 In-test WAT negative fixtures

`crates/plugins/tests/support/wat.rs` builds these at test time with `wat::parse_str`; no checked-in binaries:

- unknown import: `(component (import "test:bad/thing" (instance $bad (export "ping" (func)))) ...)`, with a core instance so the component is valid but the import is not in the Sprint A linker;
- missing exports: `(component)`; typed `Pre::new` must reject every missing mandatory export;
- wrong export type: `(component (func (export "activate") (param "unexpected" u32)))`;
- core module: `(module)`; `Component::from_binary` must return `plugins.invalid_package`;
- extra WASI import: `(component (import "wasi:cli/environment@0.2.0" (instance ...)))` only if D2 can write the full interface type; otherwise the generic `test:bad/thing` case is sufficient because the linker has no unknown imports.

### 2.3 Malformed ZIP construction

`crates/plugins/tests/support/zip_builder.rs` is a test-only raw ZIP writer with full control over local headers, central directory, names, unix modes, compression method, declared sizes, CRC and EOCD. It builds:

- valid Stored and Deflated packages around the checked-in components;
- path traversal (`../x`, `a/../../x`), absolute (`/x`), drive (`C:/x`), backslash (`a\\b`), empty/dot segments, trailing dot/space, reserved device names (`CON`, `NUL`, `COM1.txt`, `LPT9`), NUL bytes, invalid UTF-8 names;
- symlink and special-file unix modes;
- duplicate names, case-fold duplicates, NFC/NFD duplicates, file/directory prefix conflicts;
- ZIP64 EOCD, multi-volume disk numbers, encrypted flag, unsupported compression (`Bzip2` in the header even with stored data);
- overlapping byte ranges and local/central name mismatch;
- bad CRC;
- declared-size expansion overflow (declared small, deflated payload large) and cumulative overflow;
- too many entries (2,001) and archive/entry/cumulative size over 20 MiB.

Use `flate2` only inside the test support file? `flate2` is already a transitive dependency of `zip`, but not a direct dependency. To keep T1's manifest minimal, write oversized Deflate fixtures by copying a small pre-deflated payload? That cannot exceed 20 MiB. Better: add `flate2 = "1"` as a `[dev-dependencies]` entry of `plugins`; it is already in `Cargo.lock` through `zip`. T1 owns that line.

### 2.4 Runtime limit fixtures

All limit tests use `interactive_limits.wasm` with a fake `HostServices` whose `get_config` returns the mode JSON. This keeps the real Sprint A world, real host imports and real runtime path in every limit test. No second test world and no hand-written canonical ABI for the Sprint A WIT are needed.

`tests/support/fake_host.rs` implements `plugins::HostServices` with:

```rust
pub struct FakeHost {
    pub config: Mutex<ConfigSnapshot>,
    pub statuses: Mutex<Vec<(NodeBinding, String, bool)>>,
    pub inputs: Mutex<HashMap<String, NodeInput>>,
    pub http: Mutex<VecDeque<HttpOutcome>>,
    pub calls: Mutex<Vec<CallPurpose>>,
}

pub enum HttpOutcome {
    Response(PluginHttpResponse),
    Pending,
    Fail(PluginError),
}
```

`Pending` returns a future that only resolves on cancellation or deadline; the runtime must classify the result as `plugins.timeout` or `plugins.cancelled`.

### 2.5 Determinism rules

Fixtures contain no clock, randomness, network, locale or filesystem access. The `interactive_minimal` tree is a fixed string. `media_minimal` uses an `AtomicU32` for the resume counter and resets per instance. `ui_snapshot` pins the clock and storage path already. Tests use `tempfile::tempdir`, never the real data directory.

## 3. Module layout, public types and signatures

### 3.1 Crate file tree

```text
crates/plugins/
  Cargo.toml
  wit/plugin.wit
  src/plugins.rs
  src/contracts.rs
  src/manifest.rs
  src/package.rs
  src/runtime.rs
  src/scope.rs
  src/ui_schema.rs
  src/test_support.rs
  tests/contracts.rs
  tests/manifest.rs
  tests/package.rs
  tests/ui_schema.rs
  tests/runtime.rs
  tests/support/mod.rs
  tests/support/fake_host.rs
  tests/support/wat.rs
  tests/support/zip_builder.rs
  tests/fixtures/regenerate.sh
  tests/fixtures/guests/{interactive_minimal,interactive_limits,media_minimal}/
  tests/fixtures/components/{interactive_minimal,interactive_limits,media_minimal}.wasm
```

`src/plugins.rs` is owned by T1 and contains exactly:

```rust
pub mod contracts;
pub mod manifest;
pub mod package;
pub mod runtime;
pub mod scope;
pub mod ui_schema;

#[cfg(feature = "test-support")]
pub mod test_support;

pub use contracts::*;
pub use manifest::*;
pub use package::*;
pub use runtime::*;
pub use scope::*;
pub use ui_schema::*;
```

T1 creates zero-byte placeholder files for `manifest.rs`, `package.rs`, `runtime.rs`, `scope.rs`, `ui_schema.rs` and `test_support.rs` so every wave compiles. Later tasks replace only their own file. No later task edits `plugins.rs`, `Cargo.toml`, root `Cargo.toml`, or `Cargo.lock`.

`wit/plugin.wit` is the proposal's WIT 1.0.0 block (`01-plugin-kernel.md` lines 46-321) copied verbatim under `crates/plugins/wit/plugin.wit`: package `openflow:plugin@1.0.0`, interfaces `types`, `host-core`, `host-node`, `host-http`, `host-browser`, `guest-lifecycle`, `guest-ui`, `guest-node-actions`, `guest-media-provider`, and worlds `interactive-plugin`, `media-provider-plugin`, `browser-plugin`. Do not edit signatures, field order, enum order or world membership. D2 compiles `bindgen!` against it before the wave starts; if the parser rejects any construct, report it to the coordinator rather than silently changing WIT.

### 3.2 `contracts.rs`

All cross-module public data lives here. Fields are private, types are constructed by `new`/builders, and structs that expose `pub` fields are `#[non_exhaustive]` with `Default` where the crate rules require it.

```rust
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant};

use types::{AppError, CancellationToken, ErrorCode};

pub type PluginFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, AppError>> + Send + 'a>>;
pub type HostFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, PluginError>> + Send + 'a>>;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PluginId(String);
impl PluginId {
    pub fn parse(value: &str) -> Result<Self, PluginError>;
    pub fn as_str(&self) -> &str;
}
impl fmt::Display for PluginId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PluginGeneration(u64);
impl PluginGeneration {
    pub fn new(value: u64) -> Self;
    pub fn get(self) -> u64;
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PackageDigest([u8; 32]);
impl PackageDigest {
    pub fn from_bytes(bytes: &[u8]) -> Self;
    pub fn parse_hex(value: &str) -> Result<Self, PluginError>;
    pub fn as_bytes(&self) -> &[u8; 32];
    pub fn to_hex(&self) -> String;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginWorld { Interactive, MediaProvider, Browser }
impl PluginWorld {
    pub fn parse(value: &str) -> Result<Self, PluginError>;
    pub fn as_str(self) -> &'static str;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PluginMediaType { Image, Video, Audio }
impl PluginMediaType {
    pub fn parse(value: &str) -> Result<Self, PluginError>;
    pub fn as_str(self) -> &'static str;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginState { Pending, Active, Draining, Disabled, Faulted }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginError {
    code: PluginErrorCode,
    retryable: bool,
    detail_key: Option<String>,
}
impl PluginError {
    pub fn new(code: PluginErrorCode) -> Self;
    pub fn retryable(self, retryable: bool) -> Self;
    pub fn with_detail_key(self, key: impl Into<String>) -> Self;
    pub fn code(&self) -> PluginErrorCode;
    pub fn is_retryable(&self) -> bool;
    pub fn detail_key(&self) -> Option<&str>;
}
impl fmt::Display for PluginError;
impl std::error::Error for PluginError;
impl From<PluginError> for AppError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigFieldType { String, Boolean, Integer }

#[derive(Clone, Debug, PartialEq)]
pub enum ConfigValue { String(String), Boolean(bool), Integer(i64) }

#[derive(Clone, Debug, PartialEq)]
pub struct ConfigField {
    field_type: ConfigFieldType,
    default: Option<ConfigValue>,
    required: bool,
}
impl ConfigField {
    pub fn new(field_type: ConfigFieldType) -> Self;
    pub fn with_default(self, value: ConfigValue) -> Self;
    pub fn required(self, required: bool) -> Self;
    pub fn field_type(&self) -> ConfigFieldType;
    pub fn default_value(&self) -> Option<&ConfigValue>;
    pub fn is_required(&self) -> bool;
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PermissionSet {
    network_origins: BTreeSet<String>,
    node_read: bool,
    node_status: bool,
    node_output: bool,
    browser_control_origins: BTreeSet<String>,
    browser_external_origins: BTreeSet<String>,
    browser_signin_origins: BTreeSet<String>,
    browser_attach: bool,
    browser_capture: bool,
}
impl PermissionSet {
    pub fn network_origins(&self) -> &BTreeSet<String>;
    pub fn node_read(&self) -> bool;
    pub fn node_status(&self) -> bool;
    pub fn node_output(&self) -> bool;
    pub fn browser_control_origins(&self) -> &BTreeSet<String>;
    pub fn browser_external_origins(&self) -> &BTreeSet<String>;
    pub fn browser_signin_origins(&self) -> &BTreeSet<String>;
    pub fn browser_attach(&self) -> bool;
    pub fn browser_capture(&self) -> bool;
    pub fn lines(&self) -> Vec<PermissionLine>;
    pub fn is_empty(&self) -> bool;
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PermissionGrants {
    network_origins: BTreeSet<String>,
    node_read: bool,
    node_status: bool,
    node_output: bool,
    browser_control_origins: BTreeSet<String>,
    browser_external_origins: BTreeSet<String>,
    browser_signin_origins: BTreeSet<String>,
    browser_attach: bool,
    browser_capture: bool,
}
impl PermissionGrants {
    pub fn approve_all(declared: &PermissionSet) -> Self;
    pub fn intersect(&self, declared: &PermissionSet) -> Self;
    pub fn permits_origin(&self, canonical_origin: &str) -> bool;
    pub fn node_read(&self) -> bool;
    pub fn node_status(&self) -> bool;
    pub fn node_output(&self) -> bool;
    pub fn lines(&self) -> Vec<PermissionLine>;
    pub fn is_empty(&self) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PermissionLine {
    NetworkOrigin(String),
    NodeRead,
    NodeStatus,
    NodeOutput,
    BrowserControlOrigin(String),
    BrowserExternalOrigin(String),
    BrowserSigninOrigin(String),
    BrowserAttach,
    BrowserCapture,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contributions {
    settings_page: bool,
    node_actions: Vec<NodeActionContribution>,
    media_providers: Vec<MediaProviderContribution>,
}
impl Contributions {
    pub fn settings_page(&self) -> bool;
    pub fn node_actions(&self) -> &[NodeActionContribution];
    pub fn media_providers(&self) -> &[MediaProviderContribution];
}

#[derive(Clone, Debug, PartialEq)]
pub struct NodeActionContribution {
    id: String,
    label_key: String,
    node_types: BTreeSet<PluginMediaType>,
}
impl NodeActionContribution {
    pub fn new(id: impl Into<String>, label_key: impl Into<String>, node_types: BTreeSet<PluginMediaType>) -> Self;
    pub fn id(&self) -> &str;
    pub fn label_key(&self) -> &str;
    pub fn node_types(&self) -> &BTreeSet<PluginMediaType>;
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaProviderContribution { id: String }
impl MediaProviderContribution {
    pub fn new(id: impl Into<String>) -> Self;
    pub fn id(&self) -> &str;
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginManifest {
    schema_version: u32,
    id: PluginId,
    name: String,
    version: semver::Version,
    world: PluginWorld,
    wit_version: semver::Version,
    permissions: PermissionSet,
    contributions: Contributions,
    config_fields: BTreeMap<String, ConfigField>,
}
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

#[derive(Clone, Debug)]
pub struct InspectedPackage {
    manifest: PluginManifest,
    digest: PackageDigest,
    archive_bytes: u64,
    unpacked_bytes: u64,
    entry_count: usize,
    abi_checked: bool,
}
impl InspectedPackage {
    pub fn manifest(&self) -> &PluginManifest;
    pub fn digest(&self) -> &PackageDigest;
    pub fn archive_bytes(&self) -> u64;
    pub fn unpacked_bytes(&self) -> u64;
    pub fn entry_count(&self) -> usize;
    pub fn abi_checked(&self) -> bool;
}

#[derive(Clone, Debug, Default)]
pub struct Localization { dictionaries: BTreeMap<String, BTreeMap<String, String>> }
impl Localization {
    pub fn insert(&mut self, locale: impl Into<String>, entries: BTreeMap<String, String>);
    pub fn translate(&self, locale: &str, key: &str) -> Option<&str>;
    pub fn contains_key(&self, locale: &str, key: &str) -> bool;
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginSummary {
    manifest: PluginManifest,
    digest: PackageDigest,
    generation: PluginGeneration,
    state: PluginState,
}
impl PluginSummary {
    pub fn manifest(&self) -> &PluginManifest;
    pub fn digest(&self) -> &PackageDigest;
    pub fn generation(&self) -> PluginGeneration;
    pub fn state(&self) -> PluginState;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectScope {
    project_id: u64,
    epoch: u64,
    read_revision: u64,
}
impl ProjectScope {
    pub fn new(project_id: u64, epoch: u64, read_revision: u64) -> Self;
    pub fn project_id(self) -> u64;
    pub fn epoch(self) -> u64;
    pub fn read_revision(self) -> u64;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeBinding {
    project_id: u64,
    epoch: u64,
    read_revision: u64,
    canvas_revision: u64,
    symbol: String,
    media_type: PluginMediaType,
    action_id: Option<String>,
}
impl NodeBinding {
    pub fn new(project: ProjectScope, canvas_revision: u64, symbol: impl Into<String>, media_type: PluginMediaType) -> Self;
    pub fn with_action(self, action_id: impl Into<String>) -> Self;
    pub fn project_id(&self) -> u64;
    pub fn epoch(&self) -> u64;
    pub fn read_revision(&self) -> u64;
    pub fn canvas_revision(&self) -> u64;
    pub fn symbol(&self) -> &str;
    pub fn media_type(&self) -> PluginMediaType;
    pub fn action_id(&self) -> Option<&str>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaBinding { id: String, media_type: PluginMediaType }
impl MediaBinding {
    pub fn new(id: impl Into<String>, media_type: PluginMediaType) -> Self;
    pub fn id(&self) -> &str;
    pub fn media_type(&self) -> PluginMediaType;
}

#[derive(Clone, Debug, PartialEq)]
pub struct NodeReference { role: String, media: MediaBinding, media_type: PluginMediaType }
#[derive(Clone, Debug, PartialEq)]
pub struct NodeInput { prompt: String, references: Vec<NodeReference> }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigSnapshot { revision: String, json: String }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginHttpMethod { Get, Post, Put, Patch, Delete }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginHttpRequest {
    method: PluginHttpMethod,
    url: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    use_bound_auth: bool,
}
impl PluginHttpRequest {
    pub fn new(method: PluginHttpMethod, url: impl Into<String>) -> Self;
    pub fn with_header(self, name: &str, value: &str) -> Result<Self, PluginError>;
    pub fn with_body(self, body: Vec<u8>) -> Self;
    pub fn with_bound_auth(self, enabled: bool) -> Self;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginHttpResponse { status: u16, headers: Vec<(String, String)>, body: Vec<u8> }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallPurpose {
    Activate,
    Deactivate,
    RenderSettings,
    SettingsEvent,
    NodeAction,
    ProviderBind,
    ProviderGenerate,
    ProviderResume,
    ProviderCancel,
    ProviderPrice,
    ProviderBalance,
}

#[derive(Clone, Debug)]
pub struct CallContext {
    plugin: PluginId,
    digest: PackageDigest,
    generation: PluginGeneration,
    purpose: CallPurpose,
    deadline: Instant,
    cancel: CancellationToken,
}
impl CallContext {
    pub fn new(plugin: PluginId, digest: PackageDigest, generation: PluginGeneration, purpose: CallPurpose, deadline: Instant, cancel: CancellationToken) -> Self;
    pub fn plugin(&self) -> &PluginId;
    pub fn digest(&self) -> &PackageDigest;
    pub fn generation(&self) -> PluginGeneration;
    pub fn purpose(&self) -> CallPurpose;
    pub fn deadline(&self) -> Instant;
    pub fn cancellation(&self) -> &CancellationToken;
    pub fn remaining(&self) -> Duration;
    pub fn check(&self) -> Result<(), PluginError>;
}

#[derive(Clone, Debug, PartialEq)]
pub struct NodeActionInput { node: NodeLease, media_type: PluginMediaType }
impl NodeActionInput {
    pub fn new(node: NodeLease, media_type: PluginMediaType) -> Self;
    pub fn node(&self) -> &NodeLease;
    pub fn media_type(&self) -> PluginMediaType;
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NodeLease(String);
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MediaHandle(String);
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TabLease(String);
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CaptureLease(String);
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DownloadHandle(String);
impl NodeLease { pub fn token(&self) -> &str; }
impl MediaHandle { pub fn token(&self) -> &str; }
impl TabLease { pub fn token(&self) -> &str; }
impl CaptureLease { pub fn token(&self) -> &str; }
impl DownloadHandle { pub fn token(&self) -> &str; }

#[derive(Clone, Debug, PartialEq)]
pub enum HostEvent {
    NodeCancelled(NodeLease),
    DownloadCompleted(DownloadReady),
    BrowserClosed,
}
#[derive(Clone, Debug, PartialEq)]
pub struct DownloadReady { capture: CaptureLease, download: DownloadHandle, media_type: PluginMediaType, size_bytes: u64 }

pub trait HostServices: Send + Sync {
    fn get_config(&self, call: &CallContext) -> HostFuture<'_, ConfigSnapshot>;
    fn set_config(&self, call: &CallContext, expected_revision: String, json: String) -> HostFuture<'_, ConfigSnapshot>;
    fn read_node_input(&self, call: &CallContext, node: &NodeBinding) -> HostFuture<'_, NodeInput>;
    fn set_node_status(&self, call: &CallContext, node: &NodeBinding, label_key: String, cancellable: bool) -> HostFuture<'_, ()>;
    fn clear_node_status(&self, call: &CallContext, node: &NodeBinding) -> HostFuture<'_, ()>;
    fn http_send(&self, call: &CallContext, request: PluginHttpRequest) -> HostFuture<'_, PluginHttpResponse>;
}

pub trait PluginStorage: Send + Sync {
    fn read_package<'a>(&'a self, id: &'a PluginId, digest: &'a PackageDigest) -> PluginFuture<'a, Option<Vec<u8>>>;
    fn write_package<'a>(&'a self, id: &'a PluginId, digest: &'a PackageDigest, bytes: Vec<u8>) -> PluginFuture<'a, ()>;
    fn remove_packages<'a>(&'a self, id: &'a PluginId) -> PluginFuture<'a, ()>;
    fn read_config<'a>(&'a self, id: &'a PluginId, digest: &'a PackageDigest) -> PluginFuture<'a, Option<Vec<u8>>>;
    fn write_config<'a>(&'a self, id: &'a PluginId, digest: &'a PackageDigest, bytes: Vec<u8>, expected_revision: Option<String>) -> PluginFuture<'a, String>;
    fn remove_config<'a>(&'a self, id: &'a PluginId) -> PluginFuture<'a, ()>;
}
```

Stable code strings, exactly: `plugins.invalid_package`, `plugins.incompatible_version`, `plugins.not_newer`, `plugins.permission_denied`, `plugins.capability_unavailable`, `plugins.resource_limit`, `plugins.trap`, `plugins.timeout`, `plugins.cancelled`, `plugins.legacy_unsupported`, `plugins.invalid_ui`, `plugins.stale_handle`, `plugins.config_conflict`.

### 3.3 `manifest.rs`

```rust
pub const MANIFEST_SCHEMA_VERSION: u32 = 1;
pub const SUPPORTED_WIT_VERSION: &str = "1.0.0";
pub const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
pub const MAX_CONFIG_OBJECT_BYTES: usize = 64 * 1024;
pub const MAX_CONFIG_STRING_BYTES: usize = 4096;
pub const MAX_LOCALE_BYTES: usize = 256 * 1024;
pub const MAX_LOCALE_KEY_CHARS: usize = 128;
pub const MAX_LOCALE_VALUE_CHARS: usize = 4096;

pub fn parse_manifest(toml: &str) -> Result<PluginManifest, PluginError>;
pub fn require_newer_version(current: &str, incoming: &str) -> Result<(), PluginError>;
pub fn validate_config_json(manifest: &PluginManifest, json: &str) -> Result<String, PluginError>;
pub fn validate_localization(manifest: &PluginManifest, localization: &Localization) -> Result<(), PluginError>;
pub fn parse_localization(locale: &str, bytes: &[u8]) -> Result<BTreeMap<String, String>, PluginError>;
```

Rules:

- Top-level keys closed: `schema_version`, `id`, `name`, `version`, `world`, `wit_version`, `permissions`, `contributions`, `config`. Use `#[serde(deny_unknown_fields)]` and `toml`; duplicate keys are rejected by the parser.
- `schema_version` must be 1. `id` uses the 3-96 character lowercase dotted rule. `version` is SemVer. `world` is one of the three strings. `wit_version` must equal `1.0.0`; any other value is `plugins.incompatible_version`.
- `name` is 1-128 non-empty plain text, stored verbatim.
- `[permissions]` is closed. Origins must be absolute `https://` URLs with a public DNS name, no userinfo, no path/query/fragment, no IP literal, no non-default port; canonical form is `https://<idna-host>` with default port removed. Duplicate origins collapse. V1 rejects localhost, `.local`, single-label hosts and non-HTTPS.
- `[contributions]` is closed; `settings_page` defaults false; `node_actions` is an array of tables with `id`, `label_key`, `node_types`; `media_providers` is an array with `id`. IDs are 1-96 `[a-z0-9._-]`, no leading/trailing separators, unique within their array. `node_types` is non-empty, unique, one of image/video/audio. `label_key` is 1-128 `[A-Za-z0-9._-]` and must exist in the `en` dictionary; this is the only static-label install check.
- `interactive-plugin` may declare settings_page and node_actions. `media-provider-plugin` must declare at least one media provider and must not declare node actions or a settings page in Sprint A. `browser-plugin` is accepted by `inspect` but not activatable.
- `[config.fields.<key>]` keys are 1-64 `[A-Za-z0-9._-]`; each value has closed keys `type`, `default`, `required`. `type` is string/boolean/integer; `default` must match the type; string defaults are at most 4 KiB; the serialized config object at write time is at most 64 KiB. Unknown keys and type mismatches are `plugins.invalid_package`.
- `validate_config_json` parses the object, rejects duplicate JSON keys, rejects unknown fields and extra fields, fills declared defaults, rejects non-integer numbers for integer fields, rejects strings over 4 KiB, rejects required fields without values, and returns a canonical `serde_json::to_string` with sorted keys.
- Localization parsing rejects duplicate keys, non-object roots, non-string values, keys over 128 chars and values over 4 KiB. `en` is mandatory at install; `zh-CN` is optional. Fallback is runtime locale, then base language, then `en`.
- `require_newer_version`: parse both, return `plugins.not_newer` unless `incoming > current`; build-metadata-only differences are not newer.

### 3.4 `package.rs`

```rust
pub const MAX_PACKAGE_BYTES: u64 = 20 * 1024 * 1024;
pub const MAX_UNPACKED_BYTES: u64 = 20 * 1024 * 1024;
pub const MAX_PACKAGE_ENTRIES: usize = 2_000;
pub const MAX_PATH_BYTES: usize = 1024;
pub const MAX_PATH_DEPTH: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PackagePath(String);
impl PackagePath {
    pub fn parse(raw: &str) -> Result<Self, PluginError>;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Debug)]
pub struct VerifiedPackage {
    manifest: PluginManifest,
    digest: PackageDigest,
    wasm: Vec<u8>,
    locales: BTreeMap<String, String>,
    assets: BTreeMap<PackagePath, Vec<u8>>,
}
impl VerifiedPackage {
    pub fn parse(bytes: &[u8]) -> Result<Self, PluginError>;
    pub fn manifest(&self) -> &PluginManifest;
    pub fn digest(&self) -> &PackageDigest;
    pub fn wasm(&self) -> &[u8];
    pub fn locale_json(&self, locale: &str) -> Option<&str>;
    pub fn asset(&self, path: &PackagePath) -> Option<&[u8]>;
    pub fn localization(&self) -> Result<Localization, PluginError>;
}

pub fn inspect_package(bytes: &[u8]) -> Result<InspectedPackage, PluginError>;
```

Validation order:

1. Reject empty and `len > 20 MiB`. Compute SHA-256 over the raw bytes before any parsing.
2. Scan the last 64 KiB for the EOCD signature; read disk number and central-directory disk and reject non-zero (multi-volume). Read `total_entries` and reject over 2,000. Reject any ZIP64 EOCD locator/record.
3. Open `ZipArchive`, check `len <= 2_000`, `has_duplicate_names()`, `has_overlapping_entries()`, `validate_header_consistency()`, and `raw_zip64_extensible_data_sector().is_none()`.
4. For each entry, read `name_raw` and require valid UTF-8. Reject `entry.encrypted()`, `entry.is_symlink()`, special unix file types, directories with non-zero size, `compression` other than Stored/Deflated, Stored entries whose compressed size differs from size, and sizes of `u64::MAX`.
5. Validate the path: no leading `/`, no `\\`, no `:`, no NUL, no empty segment, no `.`/`..`, no trailing dot/space, each segment at most 255 bytes, total at most 1024 bytes, depth at most 32, reserved device names rejected case-insensitively before the first dot, and ASCII control characters rejected. NFC-normalize and lowercase the whole path for the collision key; reject two entries with the same key, and reject file/directory prefix conflicts in both raw and folded forms.
6. Sum declared uncompressed sizes and reject over 20 MiB. Read every entry with a `take(size + 1)` loop, require the actual length to equal the declared length, and require the cumulative actual bytes to stay at most 20 MiB. `ZipFile`'s reader validates CRC at EOF; a CRC error is `plugins.invalid_package`.
7. Layout: exactly one root `plugin.toml`, exactly one root `plugin.wasm`, zero or more `i18n/<locale>.json` at depth 2, zero or more `assets/**` regular files. Every other path is rejected. `plugin.toml` is at most 64 KiB; each locale at most 256 KiB.
8. Parse the manifest; parse every locale; build `Localization`; validate static labels; check world/contribution consistency; reject a `plugin.wasm` whose first four bytes are not `\0asm` with component version `0x0d 0x00 0x01 0x00` as `plugins.invalid_package`. ABI type-checking is not done here; `inspect_package` returns `abi_checked = false`.
9. `VerifiedPackage` retains the wasm, locale JSON strings and asset bytes in memory. Nothing is written or extracted.

Package limits are per entry and cumulative: an entry may not exceed 20 MiB, and the sum of all uncompressed entries may not exceed 20 MiB. The number 2,000 applies to all entries including implicit directories.

### 3.5 `ui_schema.rs`

```rust
pub const MAX_UI_JSON_BYTES: usize = 256 * 1024;
pub const MAX_UI_NODES: usize = 512;
pub const MAX_UI_DEPTH: usize = 16;
pub const MAX_UI_STRING_CHARS: usize = 4096;
pub const MAX_UI_ID_CHARS: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UiId(String);
impl UiId {
    pub fn parse(value: &str) -> Result<Self, PluginError>;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiSpacing { Tight, Normal, Loose }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiAlignment { Start, Center, End }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiTone { Neutral, Success, Warning, Danger }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiButtonVariant { Primary, Secondary, Danger }

#[derive(Clone, Debug, PartialEq)]
pub struct UiNode {
    id: UiId,
    label_key: Option<String>,
    a11y_key: Option<String>,
    content: UiContent,
}
impl UiNode {
    pub fn id(&self) -> &UiId;
    pub fn label_key(&self) -> Option<&str>;
    pub fn a11y_key(&self) -> Option<&str>;
    pub fn content(&self) -> &UiContent;
}

#[derive(Clone, Debug, PartialEq)]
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

#[derive(Clone, Debug, PartialEq)]
pub struct UiTree {
    root: UiNode,
    node_count: usize,
    depth: usize,
}
impl UiTree {
    pub fn parse(json: &str) -> Result<Self, PluginError>;
    pub fn root(&self) -> &UiNode;
    pub fn node(&self, id: &UiId) -> Option<&UiNode>;
    pub fn node_count(&self) -> usize;
    pub fn depth(&self) -> usize;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiEventKind { Click, Commit }

#[derive(Clone, Debug, PartialEq)]
pub enum UiEventValue { Null, Bool(bool), Text(String) }

#[derive(Clone, Debug, PartialEq)]
pub struct UiEvent {
    revision: u64,
    id: UiId,
    kind: UiEventKind,
    value: UiEventValue,
}
impl UiEvent {
    pub fn new(revision: u64, id: UiId, kind: UiEventKind, value: UiEventValue) -> Self;
    pub fn revision(&self) -> u64;
    pub fn id(&self) -> &UiId;
    pub fn kind(&self) -> UiEventKind;
    pub fn value(&self) -> &UiEventValue;
    pub fn validate(&self, tree: &UiTree) -> Result<(), PluginError>;
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiSnapshot { revision: u64, tree: UiTree }
impl UiSnapshot {
    pub fn new(revision: u64, tree: UiTree) -> Self;
    pub fn revision(&self) -> u64;
    pub fn tree(&self) -> &UiTree;
}
```

Parsing uses a flat JSON node with closed keys `id`, `type`, `labelKey`, `a11yKey`, `children`, `spacing`, `alignment`, `tone`, `variant`, `disabled`, `value`, `placeholderKey`. `type` is one of `column`, `row`, `heading`, `text`, `divider`, `badge`, `callout`, `button`, `switch`, `textInput`, `progress`. Unknown keys anywhere, duplicate JSON keys, unknown components, unknown enum values, wrong field combinations and duplicate ids are `plugins.invalid_ui`. Count every tree node, not JSON scalars. `labelKey` is the visible plain text for heading/text/badge/callout/button/switch/textInput; `a11yKey` is required on button, switch and textInput; `divider` and layout containers may omit both. `progress.value` is `null` or a finite number in `0..=1`. Strings are at most 4,096 characters; ids at most 64 characters. `validate` requires the event revision to match, the node to exist, `Click` only on button, `Commit` only on switch/textInput, `Null` only on button, `Bool` only on switch, `Text` at most 4,096 chars only on textInput.

### 3.6 `scope.rs`

```rust
pub const MAX_SCOPE_ENTRIES: usize = 4096;
pub const NODE_LEASE_TTL: Duration = Duration::from_secs(600);
pub const MEDIA_HANDLE_TTL: Duration = Duration::from_secs(1800);

#[derive(Clone)]
pub struct PluginScope { inner: Arc<ScopeInner> }
impl PluginScope {
    pub fn new(plugin: PluginId, digest: PackageDigest, generation: PluginGeneration, grants: PermissionGrants) -> Self;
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
}
```

Tokens are 128 random bits from `uuid::Uuid::new_v4().as_simple().to_string()` and are opaque to guests beyond copying. Every entry stores plugin id, digest, generation, issue time, expiry, project id, project epoch, read revision, canvas revision, symbol, media type and optional action id. `resolve_node` rejects missing, expired, revoked, or project/epoch-mismatched entries with `plugins.stale_handle`; purpose checks are applied by the runtime before exposing input/status. `set_project(Some(...))` revokes node leases from a different project or epoch; `set_project(None)` revokes all node leases. `revoke_all` also clears media handles. `issue_*` returns `plugins.resource_limit` above 4,096 live entries.

The app is responsible for comparing a resolved binding's `read_revision` and `canvas_revision` with the live project before reading input or writing status; a mismatch returns `plugins.stale_handle` and the runtime drops the entry. Project paths, raw media paths and CDP data never enter `NodeBinding` or `MediaBinding`.

### 3.7 `runtime.rs`

```rust
pub struct HostConfig { /* private */ }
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

Defaults: `max_call_fuel = 10_000_000`, general 10 s, activation 5 s, deactivation 500 ms, queue 32, inflight 8, live stores 16, memory 64 MiB, wasm stack 1 MiB, epoch tick 20 ms. The engine also sets hostcall fuel to 262,144 bytes per host call and max component handles to 4,096. Compilation concurrency is a `Semaphore(1)`.

```rust
pub struct PluginHost { /* private */ }
impl PluginHost {
    pub fn new(config: HostConfig) -> Result<Self, PluginError>;
    pub fn inspect(&self, package: &[u8]) -> Result<InspectedPackage, PluginError>;
    pub async fn load(&self, package: Vec<u8>, grants: PermissionGrants, services: Arc<dyn HostServices>) -> Result<PluginHandle, PluginError>;
    pub async fn unload(&self, id: &PluginId) -> Result<(), PluginError>;
    pub async fn unload_generation(&self, id: &PluginId, generation: PluginGeneration) -> Result<(), PluginError>;
    pub fn active(&self, id: &PluginId) -> Option<PluginHandle>;
    pub fn list(&self) -> Vec<PluginSummary>;
}

#[derive(Clone)]
pub struct PluginHandle { /* private */ }
impl PluginHandle {
    pub fn id(&self) -> &PluginId;
    pub fn manifest(&self) -> &PluginManifest;
    pub fn digest(&self) -> &PackageDigest;
    pub fn generation(&self) -> PluginGeneration;
    pub fn state(&self) -> PluginState;
    pub fn scope(&self) -> &PluginScope;
    pub fn translate(&self, locale: &str, key: &str) -> Option<String>;
    pub async fn render_settings(&self, cancel: CancellationToken) -> Result<UiSnapshot, PluginError>;
    pub async fn settings_event(&self, event: UiEvent, cancel: CancellationToken) -> Result<UiSnapshot, PluginError>;
    pub async fn invoke_node_action(&self, action_id: &str, input: NodeActionInput, cancel: CancellationToken) -> Result<(), PluginError>;
    pub async fn notify_host_event(&self, event: HostEvent) -> Result<(), PluginError>;
    pub fn provider(&self, provider_id: &str) -> Result<ProviderHandle, PluginError>;
}

#[derive(Clone, Debug, PartialEq)]
pub struct LegacyMapping { format_id: String, remote_id_key: Option<String>, model_key: Option<String>, media_type_key: String }
impl LegacyMapping { pub fn new(format_id: impl Into<String>, media_type_key: impl Into<String>) -> Self; pub fn with_remote_id_key(self, key: impl Into<String>) -> Self; pub fn with_model_key(self, key: impl Into<String>) -> Self; }

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderCatalog { descriptor_json: String, model_schemas_json: String, legacy_mappings: Vec<LegacyMapping> }
impl ProviderCatalog { pub fn descriptor_json(&self) -> &str; pub fn model_schemas_json(&self) -> &str; pub fn legacy_mappings(&self) -> &[LegacyMapping]; }

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderBinding { provider_id: String, settings_json: String }
impl ProviderBinding { pub fn new(provider_id: impl Into<String>, settings_json: impl Into<String>) -> Self; }

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderReference { role: String, media: MediaHandle, media_type: PluginMediaType }

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderGenerateRequest {
    model_id: String,
    media_type: PluginMediaType,
    prompt: String,
    negative_prompt: Option<String>,
    mode: String,
    parameters_json: String,
    references: Vec<ProviderReference>,
    reference_order: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderTaskData { remote_id: Option<String>, extra_json: String }
impl ProviderTaskData { pub fn remote_id(&self) -> Option<&str>; pub fn extra_json(&self) -> &str; }

#[derive(Clone, Debug, PartialEq)]
pub enum ProviderArtifact {
    Remote { url: String, expires_at_unix_ms: Option<u64> },
    Inline { media_type: PluginMediaType, bytes: Vec<u8> },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProviderSubmission { Pending(ProviderTaskData), Completed(Vec<ProviderArtifact>) }

#[derive(Clone, Debug, PartialEq)]
pub enum ProviderPoll { Waiting(Option<f32>), Completed(Vec<ProviderArtifact>), Failed, Cancelled }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderCancelOutcome { Cancelled, AlreadyFinished, Unsupported, Unconfirmed }

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderPriceRequest { model_id: String, media_type: Option<PluginMediaType>, parameters_json: String, reference_metadata_json: String }

#[derive(Clone)]
pub struct ProviderHandle { /* private */ }
impl ProviderHandle {
    pub fn provider_id(&self) -> &str;
    pub async fn bind(&self, binding: ProviderBinding, cancel: CancellationToken) -> Result<ProviderCatalog, PluginError>;
    pub async fn generate(&self, request: ProviderGenerateRequest, cancel: CancellationToken) -> Result<ProviderSubmission, PluginError>;
    pub async fn resume(&self, task: ProviderTaskData, cancel: CancellationToken) -> Result<ProviderPoll, PluginError>;
    pub async fn cancel(&self, task: ProviderTaskData, cancel: CancellationToken) -> Result<ProviderCancelOutcome, PluginError>;
    pub async fn price(&self, request: ProviderPriceRequest, cancel: CancellationToken) -> Result<Option<String>, PluginError>;
    pub async fn balance(&self, cancel: CancellationToken) -> Result<Option<String>, PluginError>;
}
```

`PluginHost::inspect` = `VerifiedPackage::parse` + compile with the shared engine + `Linker::instantiate_pre` + typed `InteractivePluginPre::new`/`MediaProviderPluginPre::new`. `plugins.invalid_package` is a ZIP/manifest/not-a-component failure; `plugins.incompatible_version` is a valid component whose imports, exports or world types do not match the manifest world; `plugins.capability_unavailable` is a browser-world load or an engine creation failure. The compiled component cache is keyed by `PackageDigest` and stores `Arc<wasmtime::component::Component>`; it is never persisted or deserialized from disk.

`PluginHost::load`:

1. Parse the package again and compare its digest with the caller's registry value only at the app layer; the runtime trusts the bytes and returns the digest in the handle.
2. Check the world. Browser returns `plugins.capability_unavailable`.
3. Acquire the compile semaphore and then `spawn_blocking(Component::from_binary)`; enforce the caller deadline while waiting.
4. Acquire the live-store budget (16).
5. Create a `Store<StoreData>` with `Store::new` or `try_new`, install the `ResourceLimiter`, `set_fuel`, `set_epoch_deadline(1)`, `epoch_deadline_callback`, `set_hostcall_fuel(262_144)`, `set_max_component_handles(4_096)`, and `fuel_async_yield_interval(Some(1_000_000))`.
6. Instantiate with `InstantiateAsync` and the typed `Pre`, then call `activate` under the 5 s activation budget with a fresh cancellation token.
7. On success set state `Active`, insert under `(PluginId, PluginGeneration)`, update the active pointer, return the handle. On any activation error, drop the Store and return the mapped error; no handle is inserted.

`PluginHandle` actor model:

- One tokio task per active generation owns `Store<StoreData>` exclusively.
- `PluginHandle` holds an `mpsc::Sender<Command>` with capacity 32, a generation cancellation token, an atomic state and `Arc<PluginMeta>` (manifest, digest, generation, localization, scope, services).
- Every call computes an absolute deadline before enqueueing (`Instant::now() + general_timeout`), acquires a global inflight permit (8) with `timeout_at`, then `try_send`s; full queue is `plugins.resource_limit`.
- Commands carry the deadline and cancellation token. The actor re-checks both before entering the Store and sets `StoreData.call`.
- The guest call races `tokio::select!` between the typed async call and `cancel.cancelled()`/`sleep_until(deadline)`. On cancellation, timeout, trap, fuel exhaustion or epoch interruption the actor drops the Store, marks the generation `Faulted`, replies with the mapped error and exits. It never reuses a poisoned Store and never auto-replays.
- A normal `unload` sets `Draining`, cancels the generation token, drains queued commands with `plugins.cancelled`, calls `deactivate` only if no guest call is in flight, waits at most 500 ms, then drops the Store and marks `Disabled`. A trap during deactivate is also `Disabled`; repeated faults latch `Faulted`.
- `unload(id)` unloads every generation for the id; `unload_generation` targets one generation and is used by upgrade rollback.
- `state()` transitions are strictly `Pending -> Active -> Draining -> Disabled` or `Pending/Active -> Draining -> Faulted`; no other transition is allowed. `Disabled` and `Faulted` are terminal for that generation.

`StoreData` implements both worlds' generated `Host` traits. Host methods resolve tokens with `PluginScope`, build a `CallContext` clone, call `HostServices`, and convert `PluginError` into the WIT `failure` record with `code` and an allowlisted `detail-key`. Unknown host errors trap; guest `failure` codes are allowlisted and unknown codes map to `plugins.trap`.

Resource limiter: `memory_growing` rejects a desired per-memory size over 64 MiB or a cumulative total over the store budget and sets an exceeded flag; `table_growing` rejects over 10,000 elements. The runtime inspects the flag after a failed call to classify `plugins.resource_limit` rather than `plugins.trap`. Blocking host operations are forbidden; every `HostServices` method is async and receives the absolute deadline and cancellation token, and must cap sub-operation timeouts to `remaining()`.

`render_settings`/`settings_event` keep `revision` inside the actor. `render_settings` increments to 1 on the first tree; `settings_event` requires `event.revision == current_revision`, `event.validate(last_tree)`, then calls the guest and returns a new `UiSnapshot` with `revision + 1`. A stale event is `plugins.stale_handle`; an invalid tree is `plugins.invalid_ui`. A guest `on-settings-event` error returns the mapped error and keeps the last valid tree.

`ProviderHandle` is a thin clone over the same actor for media worlds; it checks the contribution ID at construction and maps each call to the matching WIT export. It does not parse or validate the catalog JSON; Sprint B does that in `providers`.

### 3.8 `plugins.rs` exports

`plugins.rs` re-exports every public item of the six modules. Important callable items are `inspect_package`, `parse_manifest`, `require_newer_version`, `validate_config_json`, `validate_localization`, `VerifiedPackage`, `PackagePath`, `PluginHost`, `HostConfig`, `PluginHandle`, `ProviderHandle`, `PluginScope`, `UiTree`, `UiSnapshot`, `UiEvent`, and the contracts types. No generated Wasmtime types are public.

### 3.9 App-side: `crates/app/src/plugins_runtime.rs`

`crates/app/Cargo.toml` adds:

```toml
plugins.workspace = true
rustix = { version = "1", features = ["fs"] }
```

Change `[features] test-support = ["dep:tempfile", "plugins/test-support"]`.

`Shared` gains one field:

```rust
pub(crate) plugins: Arc<crate::plugins_runtime::PluginService>,
```

`PluginService`:

```rust
pub(crate) struct PluginService { /* private */ }
impl PluginService {
    pub(crate) async fn new(
        runtime: tokio::runtime::Handle,
        data_directory: &Path,
        settings: workspace::SettingsStore,
        credentials: Arc<dyn crate::contracts::CredentialStore>,
    ) -> Result<Self, AppError>;
    pub(crate) async fn initialize(&self, handle: AppHandle) -> Result<(), AppError>;
    pub(crate) async fn shutdown(&self);
    pub(crate) fn capability_error(&self) -> Option<AppError>;
    pub(crate) fn node_actions(&self, snapshot: &SemanticSnapshot, address: &str, locale: &str) -> Vec<PluginNodeAction>;
    pub(crate) fn node_status(&self, address: &str) -> Vec<PluginNodeStatus>;
}
```

`new` opens a `Workspace` at the data directory through `WorkspaceRoot::open_or_create`, creates `PluginHost::new(HostConfig::new(runtime))`, and stores `WorkspacePluginStorage`, `PluginConfigStore`, `PluginStatusStore`, `PendingInstalls` and `AppPluginHost` wiring. If engine creation fails, it records the `AppError` and leaves the host as `None`; every plugin command returns that error and the UI shows the capability banner. `initialize` reads `plugins/registry.json`, verifies each active digest's package exists, loads enabled plugins in registry order, publishes handles, builds node-action snapshots and emits `AppEvents::PluginsChanged`.

`WorkspacePluginStorage` implements `plugins::PluginStorage` with `Workspace`:

- packages: `plugins/packages/<id>/<digest>.ofplugin`, exclusive create with mode 0o600; an existing identical digest is accepted, a different byte length is `workspace.Conflict`;
- configs: `plugins/config/<id>/<digest>.json`, atomic overwrite with CAS; `write_config` returns a new 128-bit revision string stored in the document;
- package removal: `plugins/packages/<id>/` recursively via workspace; config retained unless `remove_config` is called.

Registry file `plugins/registry.json` (0600, atomic overwrite, revision CAS):

```json
{
  "schemaVersion": 1,
  "plugins": [
    {
      "id": "example.preferences",
      "activeDigest": "64 hex characters",
      "version": "1.0.0",
      "enabled": true,
      "permissions": {
        "networkOrigins": [],
        "nodeRead": true,
        "nodeStatus": true,
        "nodeOutput": false,
        "browserControlOrigins": [],
        "browserExternalOrigins": [],
        "browserSigninOrigins": [],
        "browserAttach": false,
        "browserCapture": false
      },
      "installedAtUnixMs": 0
    }
  ]
}
```

`PluginConfigStore` document `plugins/config/<id>/<digest>.json`:

```json
{
  "schemaVersion": 1,
  "revision": "128-bit hex",
  "values": {}
}
```

Config values are validated by `plugins::validate_config_json` before write; secrets never enter this file.

Install ticket:

```rust
struct PendingInstall {
    package: Arc<[u8]>,
    inspected: plugins::InspectedPackage,
    created_at: Instant,
    consumed: bool,
}
```

`inspect_plugin_package(path)` opens the selected file with `rustix::fs::open(O_RDONLY | O_NOFOLLOW | O_CLOEXEC)`, rejects non-regular files and files over 20 MiB, reads the bytes once, calls `PluginHost::inspect` (or `inspect_package` if no host), rejects a version that is not newer for an installed id, creates a random ticket, stores it for 5 minutes, and returns `PluginInstallPreview`. The path is never used again. `confirm_plugin_install(ticket, grants)` removes the entry atomically (single use), checks expiry, writes the exact stored bytes through `PluginStorage::write_package`, builds candidate config from compatible matching fields, validates and loads the candidate generation, and only after activation writes the registry entry with the new digest/version/grants/config pointer. On failure it unloads the candidate, restores the previous registry entry and grants, and keeps the old generation active. `cancel_plugin_install` removes the pending entry.

`PluginService` serializes install, enable, revoke, upgrade and uninstall per plugin id with a `tokio::sync::Mutex` map; registry writes use revision CAS and publish `AppEvent::PluginsChanged { generation }` only after durable success. Enable loads the active digest; disable drains and revokes; revoke replaces grants with a validated subset, reloads, and restores the old grants on failure; uninstall removes the registry entry and package files but keeps config, credentials and project assets unless `delete_data` is true, which requires a separate explicit confirmation.

Legacy inventory is read-only in `plugins_runtime.rs`: scan `data_directory/nodes/*.umd.js`, `tools/*.tool.js`, `ext/*.ext.js` and `ext/ext-*.umd.js`, skip symlinks/directories/unreadable entries, read the `.disabled` marker, and expose name/type/enabled/installed-at only. It never executes or rewrites legacy files and surfaces `plugins.legacy_unsupported`.

`AppHandle` methods:

```rust
impl AppHandle {
    pub fn plugin_capability_error(&self) -> Option<AppError>;
    pub async fn plugin_inventory(&self) -> Result<Vec<InstalledPluginSummary>, AppError>;
    pub async fn inspect_plugin_package(&self, path: PathBuf) -> Result<PluginInstallPreview, AppError>;
    pub async fn confirm_plugin_install(&self, ticket: PluginInstallTicket, grants: PermissionGrants) -> Result<InstalledPluginSummary, AppError>;
    pub fn cancel_plugin_install(&self, ticket: PluginInstallTicket);
    pub async fn set_plugin_enabled(&self, id: PluginId, enabled: bool) -> Result<InstalledPluginSummary, AppError>;
    pub async fn revoke_plugin_permissions(&self, id: PluginId, grants: PermissionGrants) -> Result<InstalledPluginSummary, AppError>;
    pub async fn uninstall_plugin(&self, id: PluginId, delete_data: bool) -> Result<(), AppError>;
    pub async fn plugin_settings(&self, id: &PluginId) -> Result<PluginSettingsView, AppError>;
    pub async fn plugin_settings_event(&self, id: &PluginId, event: plugins::UiEvent) -> Result<PluginSettingsView, AppError>;
    pub fn plugin_node_actions(&self, snapshot: &SemanticSnapshot, address: &str, locale: &str) -> Vec<PluginNodeAction>;
    pub fn plugin_node_status(&self, address: &str) -> Vec<PluginNodeStatus>;
    pub async fn invoke_plugin_node_action(&self, request: PluginNodeActionRequest, cancel: CancellationToken) -> Result<(), AppError>;
    pub async fn cancel_plugin_node_action(&self, address: String) -> Result<(), AppError>;
    pub async fn plugin_http_request(&self, call: PluginHttpCall) -> Result<connectors::HttpResponse, AppError>;
}
```

`PluginNodeActionRequest` is app-owned and resolves the live epoch internally:

```rust
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginNodeActionRequest {
    plugin: PluginId,
    action_id: String,
    address: String,
    canvas: WorkspacePath,
}
impl PluginNodeActionRequest {
    pub fn new(plugin: PluginId, action_id: impl Into<String>, address: impl Into<String>, canvas: WorkspacePath) -> Self;
    pub fn plugin(&self) -> &PluginId;
    pub fn action_id(&self) -> &str;
    pub fn address(&self) -> &str;
    pub fn canvas(&self) -> &WorkspacePath;
}
```

`invoke_plugin_node_action` resolves the node through `SemanticSnapshot::row(address)`, checks the contribution's `node_types`, checks the plugin is active/enabled, builds a `NodeBinding` from `SemanticRunScope` (`ProjectEpoch`, read token) and `SemanticCanvasView` (canvas revision), issues a node lease, and calls `PluginHandle::invoke_node_action`. `cancel_plugin_node_action` calls `scope.revoke_node` first, then sends `HostEvent::NodeCancelled(lease)`, clears the status projection and emits the event.

`AppHandle::plugin_node_actions` is synchronous and pure over the passed `SemanticSnapshot`: it walks active plugins, filters contributions by the row's media type and the plugin's grants/state, and resolves labels through the plugin `Localization` with the supplied locale. `plugin_node_status` reads the transient `PluginStatusStore`. The status key is `(project id, project epoch, canvas path, symbol, generation)`; it is independent of `TaskState`, `SemanticTaskState`, `RunBarPhase`, persisted outputs and DAG scheduling. Node status updates and UI event payloads accept no paths, URLs, HTML or arbitrary theme values.

`AppEvent` additions, scoped by generation and project:

```rust
PluginsChanged { generation: PluginGeneration },
PluginSettingsChanged { plugin: PluginId, generation: PluginGeneration, revision: u64 },
PluginNodeStatusChanged { project: u64, epoch: u64, address: String, generation: PluginGeneration },
```

`AppState` adds `AppStateEvent::PluginsChanged` and handles the three events by refreshing inventory, plugin settings snapshots and node status caches; views never call async app methods from `render`.

### 3.10 App-side: `crates/app/src/adapters/plugin_host.rs`

This file implements `plugins::HostServices` and the HTTP policy seam.

```rust
pub(crate) struct AppPluginHost { /* Weak<Shared>, configs, statuses, http */ }
impl plugins::HostServices for AppPluginHost { /* the six methods */ }

pub(crate) trait PluginHttpPort: Send + Sync {
    fn send<'a>(&'a self, call: &'a plugins::CallContext, request: plugins::PluginHttpRequest)
        -> Pin<Box<dyn Future<Output = Result<plugins::PluginHttpResponse, AppError>> + Send + 'a>>;
}

pub(crate) struct ConnectorHttpPort { /* connector settings snapshot, WebClient factory */ }
impl PluginHttpPort for ConnectorHttpPort;
```

`get_config` reads the `PluginConfigStore` for `(call.plugin, call.digest)` and strips reserved secret keys (`apiKey`, `apiKeyRef`, `authorization`, `token`, `secret`, `password`, `headers` with auth names) before returning. `set_config` validates the JSON against the manifest, applies CAS, persists through `PluginStorage`, and emits `PluginSettingsChanged`. `read_node_input` compares the binding's read/canvas revisions with the live project and snapshot, returns `plugins.stale_handle` on mismatch, and builds references from app-owned media bindings only. `set_node_status`/`clear_node_status` check the `node_status` grant, the active action and the dictionary key, update `PluginStatusStore`, and emit `PluginNodeStatusChanged`. No host method returns a path, URL or credential reference.

`http_send` rejects `use_bound_auth = true` with `plugins.capability_unavailable` in Sprint A, rejects non-HTTPS origins and any origin not in the live `PermissionGrants ∩ PermissionSet`, rejects forbidden headers, caps the request body at 2 MiB and the response at 2 MiB, and derives the deadline and cancellation only from `CallContext`. The policy disables `WebClient`'s redirect loop, uses a direct transport that ignores system/environment proxies, validates the canonical origin, every resolved DNS candidate and the actual connected address, and rejects loopback, private, link-local, multicast and unspecified addresses. `AppHandle::plugin_http_request(call)` is the only public entry; `crates/app/tests/connectors_tools.rs` is updated to construct a `PluginHttpCall`.

### 3.11 UI-side files

`crates/ui/src/plugin_ui.rs`:

```rust
#[derive(Default)]
pub struct PluginUiElements { inputs: HashMap<plugins::UiId, Entity<InputState>> }

impl PluginUiElements {
    pub fn sync(&mut self, plugin: &plugins::PluginId, tree: &plugins::UiTree, window: &mut Window, cx: &mut Context<Self>);
    pub fn render(
        &self,
        snapshot: &app::PluginSettingsView,
        locale: &str,
        on_event: impl Fn(app::UiEvent, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement;
}
```

`sync` creates an `InputState` for each new `textInput` id, updates its value/placeholder with `set_value`, and drops states for removed ids. It is called when a new `PluginSettingsView` arrives, never inside `render`. `render` maps every `UiContent` to a GPUI Kit/design element, uses only `AppTheme` tokens, and calls `on_event` with `UiEvent::new(snapshot.revision(), id, kind, value)`. Buttons emit `Click`/`Null`; switches emit `Commit`/`Bool`; text inputs emit `Commit`/`Text` on Enter or blur. Layout gaps map tight/normal/loose to `theme.style.space.control_gap`, `section_gap`, `panel_gap`. Every interactive element uses `ElementId::from((ElementId::from(format!("plugin-{}", plugin.as_str())), node.id().as_str()))`.

`crates/ui/src/home/plugins.rs::PluginsView` becomes a real entity: `PluginsView::new(app_state: Entity<AppState>, window, cx)`, `install` opens `Dialogs::select_file` through `AppHandle`, shows `PluginInstallPreview` in an `AppDialog` with permission lines, confirms through `confirm_plugin_install`, and renders an installed-plugin `SimpleTable` with enable switches, Configure, Revoke and Uninstall actions. `crates/ui/src/settings/shell_and_general.rs` gains `PluginsSettingsPage` (same file), a `SettingsShell` field `plugins: Entity<PluginsSettingsPage>`, and replaces `render_plugins` with a page that lists plugins, renders the selected plugin's `PluginUiElements` tree in a `surface_card`, and shows loading/empty/error/disabled states. `crates/ui/src/canvas/nodes/semantic.rs::open_node_menu` reads `app_state.plugin_node_actions(&address, &locale)` and `node_menu` appends only actions whose plugin is active and whose node type matches; selecting one calls `AppHandle::invoke_plugin_node_action` through a stored cancellation token. `node_menu` items have no `ElementId` in the kit API; stable action order plus the plugin/action id are the identity, and the UI test asserts visibility through the app cache. `crates/ui/src/shell/root.rs` is updated only for the `PluginsView::new` signature.

`crates/ui/src/state/app_state.rs` adds `plugin_node_actions` and `plugin_node_status` read methods and the three event handlers. `crates/ui/src/snapshot.rs` adds overlay variants `PluginInstallConfirm`, `PluginUninstallConfirm` and slugs `plugin-install-confirm`, `plugin-uninstall-confirm`; `crates/ui/examples/ui_snapshot.rs` seeds `plugins::test_support::INTERACTIVE_MINIMAL` through `TestAppHarness::install_plugin_package` and adds a plugin node action to the sample semantic node.

### 3.12 Invariants

- Lifecycle: `Pending -> Active -> Draining -> Disabled/Faulted`; only `load` creates a new generation; `Disabled`/`Faulted` are terminal for that generation; every retired handle returns `plugins.stale_handle`.
- Generation: one `PluginGeneration` per successful load; handle, scope, actor, status and UI revision all carry the generation; app events carry it and stale events are ignored.
- Scope: capability tokens are random, opaque, single-purpose, time-bounded and revoked on project switch/close, node removal, generation replacement, disable, revoke and uninstall; entries bind plugin digest/generation, project id/epoch, read revision, canvas revision, symbol, media type and action id; no token crosses the guest/host boundary as data beyond the token string.
- Install ticket: one-shot, 5-minute TTL, bound to the exact SHA-256 of the exact bytes that were inspected; confirmation never re-reads the source path; registry write is the durable commit point and the active pointer is authoritative after a crash.
- Package: archive ≤ 20 MiB, unpacked total ≤ 20 MiB, entries ≤ 2,000, only Stored/Deflated, no ZIP64/multi-volume/encryption/symlinks/special files/traversal/collisions; package bytes immutable after install; digest covers the raw bytes.
- UI: raw tree ≤ 256 KiB before parsing, nodes ≤ 512, depth ≤ 16, strings ≤ 4 KiB, ids unique per slot; host-assigned monotonic revisions; one in-flight event per settings page; stale revisions dropped; no secrets, paths, URLs, HTML or arbitrary theme values in guest-visible data.
- Config: object ≤ 64 KiB, string field ≤ 4 KiB, closed fields, CAS revision, secrets stripped before `get-config`.
- Node status: keyed by project epoch/canvas/symbol/generation/lease, transient, independent of task state, cleared on node removal/project close/generation replacement.
- HTTP: 2 MiB request/response caps, HTTPS public origins only, no redirects, no system proxy, no loopback/private/link-local, no credentials in Sprint A.
- Logging: plugin id, version, call type, duration, fuel and stable code only; never arguments, URLs, paths, page content, credentials or backtraces.

## 4. Task split

Shared-file ownership: T1 owns root `Cargo.toml`, `Cargo.lock`, `crates/plugins/Cargo.toml`, `crates/plugins/src/plugins.rs`, `crates/plugins/wit/plugin.wit`, `crates/plugins/src/contracts.rs`, and creates the empty module placeholders. T5 owns `crates/app/Cargo.toml` and all app shared files. T6 owns all UI and locale files. No two tasks edit one file.

### Wave 1

| Id | Title | Owned files | Depends on | Difficulty |
| --- | --- | --- | --- | --- |
| T1 | Plugin crate foundation: dependencies, WIT, contracts, error/permission model | root `Cargo.toml`, `Cargo.lock`, `crates/plugins/Cargo.toml`, `crates/plugins/wit/plugin.wit`, `crates/plugins/src/plugins.rs`, `crates/plugins/src/contracts.rs`, zero-byte `manifest.rs`/`package.rs`/`runtime.rs`/`scope.rs`/`ui_schema.rs`/`test_support.rs`, `crates/plugins/tests/contracts.rs` | none | HARD (WIT/bindgen/feature precision) |

T1 acceptance (`crates/plugins/tests/contracts.rs`): `plugin_id_accepts_dotted_lowercase_and_rejects_invalid_segments`, `permission_grants_intersect_declared_and_approved`, `permission_lines_are_canonical_and_deduplicated`, `error_codes_map_to_stable_plugin_codes`, `upgrade_requires_strictly_newer_precedence`, `config_field_rejects_type_mismatch_and_oversized_string`. Commands: `cargo check -p plugins`, `cargo test -p plugins --test contracts`, `cargo metadata --locked --no-deps`.

### Wave 2

| Id | Title | Owned files | Depends on | Difficulty |
| --- | --- | --- | --- | --- |
| T2 | Manifest and ZIP package verification, fixtures and test support | `crates/plugins/src/manifest.rs`, `crates/plugins/src/package.rs`, `crates/plugins/src/test_support.rs`, `crates/plugins/tests/manifest.rs`, `crates/plugins/tests/package.rs`, `crates/plugins/tests/support/mod.rs`, `crates/plugins/tests/support/zip_builder.rs`, `crates/plugins/tests/fixtures/**` | T1 | HARD (security boundary) |
| T3 | Declarative UI schema and event validation | `crates/plugins/src/ui_schema.rs`, `crates/plugins/tests/ui_schema.rs` | T1 | NORMAL |

T2 acceptance: `manifest_parses_minimal_settings_page_package`, `manifest_rejects_unknown_keys_and_schema_versions`, `manifest_rejects_invalid_ids_versions_and_worlds`, `manifest_requires_unique_node_action_ids_and_media_providers`, `manifest_validates_static_labels_in_english_dictionary`, `manifest_rejects_config_field_type_mismatches`, `package_accepts_interactive_and_media_provider_packages`, `package_digest_is_stable_and_covers_all_bytes`, `package_requires_exactly_one_root_manifest_and_component`, `package_rejects_path_traversal_absolute_drive_and_backslash_names`, `package_rejects_symlink_and_special_entries`, `package_rejects_duplicate_case_folded_and_normalized_names`, `package_rejects_file_directory_prefix_conflicts`, `package_rejects_reserved_device_names`, `package_rejects_zip64_multi_volume_and_encrypted_archives`, `package_rejects_entry_and_cumulative_expansion_over_limit`, `package_rejects_local_header_central_directory_mismatch_and_bad_crc`, `package_rejects_core_module_instead_of_component`, `package_rejects_unsupported_compression_methods`, `package_rejects_unknown_root_entries`, `package_accepts_bounded_assets_and_locales`. Commands: `cargo test -p plugins --test manifest --test package`.

T3 acceptance: `ui_tree_parses_every_component_type`, `ui_tree_rejects_unknown_keys_components_and_event_kinds`, `ui_tree_rejects_duplicate_ids_in_a_slot`, `ui_tree_enforces_node_depth_and_string_limits`, `ui_tree_requires_labels_on_interactive_nodes`, `ui_tree_rejects_non_finite_or_out_of_range_progress`, `settings_event_requires_current_revision_and_matching_kind`, `localization_falls_back_from_runtime_locale_to_base_language_to_english`. Commands: `cargo test -p plugins --test ui_schema`.

### Wave 3

| Id | Title | Owned files | Depends on | Difficulty |
| --- | --- | --- | --- | --- |
| T4 | Runtime, ABI, actor lifecycle, scopes, limits and provider calls | `crates/plugins/src/runtime.rs`, `crates/plugins/src/scope.rs`, `crates/plugins/tests/runtime.rs`, `crates/plugins/tests/support/fake_host.rs`, `crates/plugins/tests/support/wat.rs` | T1, T2, T3 | HARD (Wasmtime/concurrency/security) |

T4 acceptance (`crates/plugins/tests/runtime.rs`): `inspect_accepts_both_sprint_a_worlds_and_rejects_unknown_imports`, `inspect_rejects_missing_or_mistyped_exports_and_core_modules`, `load_activates_and_unload_disables_a_plugin`, `unload_rejects_later_calls_with_stale_handle`, `activate_trap_marks_generation_faulted_without_affecting_other_plugins`, `fuel_exhaustion_returns_resource_limit_and_keeps_host_alive`, `epoch_deadline_returns_timeout`, `memory_growth_hits_resource_limiter_and_returns_resource_limit`, `queued_calls_cancel_before_entering_store`, `in_flight_call_cancellation_drops_store_and_returns_cancelled`, `hanging_http_import_obeys_shared_deadline`, `revocation_invalidates_outstanding_node_leases`, `cross_project_node_lease_is_rejected_as_stale`, `node_status_requires_active_action_and_permitted_label`, `deactivate_runs_under_separate_budget_and_fault_drops_store`, `two_plugin_generations_share_engine_but_not_stores_or_scopes`, `provider_bind_generate_resume_cancel_price_balance_round_trip`, `settings_event_with_stale_revision_is_dropped`, `invalid_settings_tree_returns_invalid_ui`. Commands: `cargo test -p plugins --test runtime`, `cargo test -p plugins`.

### Wave 4

| Id | Title | Owned files | Depends on | Difficulty |
| --- | --- | --- | --- | --- |
| T5 | App wiring: service, storage, install lifecycle, host services, node actions, events | `crates/app/Cargo.toml`, `crates/app/src/plugins_runtime.rs`, `crates/app/src/adapters/plugin_host.rs`, `crates/app/src/adapters.rs`, `crates/app/src/app.rs`, `crates/app/src/runtime.rs`, `crates/app/src/startup.rs`, `crates/app/src/contracts.rs`, `crates/app/src/test_support.rs`, `crates/app/tests/plugins_runtime.rs`, `crates/app/tests/connectors_tools.rs` | T4 | HARD (concurrency/security/app lifecycle) |

T5 acceptance (`crates/app/tests/plugins_runtime.rs`): `install_binds_ticket_to_package_bytes_and_digest`, `replaced_package_between_inspect_and_confirm_is_rejected`, `install_ticket_is_single_use_and_expires`, `same_plugin_digest_change_requires_reconfirmation`, `upgrade_requires_newer_version_and_rolls_back_on_failed_activation`, `failed_candidate_config_build_restores_previous_config_and_grants`, `registry_active_pointer_survives_crash_recovery`, `disable_revokes_leases_and_reenable_publishes_new_generation`, `uninstall_keeps_config_and_credentials_until_explicit_purge`, `settings_round_trip_preserves_unknown_keys`, `legacy_javascript_plugins_are_inventory_only`, `node_action_visibility_follows_project_epoch_and_node_type`, `node_status_is_scoped_to_project_canvas_symbol_and_generation`, `http_grants_are_intersected_with_live_manifest_and_origin_policy`, `plugin_events_are_scoped_by_generation_and_project`. Commands: `cargo check -p app`, `cargo test -p app --test plugins_runtime`, `cargo test -p workspace --test settings --test operations`.

### Wave 5

| Id | Title | Owned files | Depends on | Difficulty |
| --- | --- | --- | --- | --- |
| T6 | Native UI: declarative renderer, home plugins, settings plugins, node menu, snapshots | `crates/ui/src/plugin_ui.rs`, `crates/ui/src/home/plugins.rs`, `crates/ui/src/settings/shell_and_general.rs`, `crates/ui/src/canvas/nodes/semantic.rs`, `crates/ui/src/state/app_state.rs`, `crates/ui/src/shell/root.rs`, `crates/ui/src/snapshot.rs`, `crates/ui/examples/ui_snapshot.rs`, `crates/ui/locales/plugins.yml`, `crates/ui/locales/settings_general.yml`, `crates/ui/locales/errors.yml`, `crates/ui/locales/canvas_nodes.yml`, `crates/ui/tests/plugin_ui.rs`, `crates/ui/tests/semantic_canvas.rs` | T5 | NORMAL |

T6 acceptance (`crates/ui/tests/plugin_ui.rs`): `renders_every_declarative_component`, `settings_event_carries_element_id_kind_and_value`, `stale_tree_is_not_rendered_after_error`, `install_dialog_lists_permissions_and_cancel_calls_no_app_command`, `uninstall_dialog_names_target_and_restores_focus`, `node_menu_appends_only_permitted_plugin_actions`, `node_menu_excludes_actions_for_wrong_media_type`, `empty_and_unavailable_states_render`, `plugin_settings_page_switches_between_plugins`. Commands: `cargo test -p ui --test plugin_ui --test style_hygiene --test i18n --test semantic_canvas`.

### Wave 6

| Id | Title | Owned files | Depends on | Difficulty |
| --- | --- | --- | --- | --- |
| T7 | Contract/module docs sync and bilingual user guide | `docs/architecture/modules/plugins.md`, `docs/user-guide/en/10-models-connectors-and-plugins.md`, `docs/user-guide/en/11-settings-and-customization.md`, `docs/user-guide/zh-CN/10-models-connectors-and-plugins.md`, `docs/user-guide/zh-CN/11-settings-and-customization.md` | T1-T6 | NORMAL |

T7 updates the plugins module document to the three worlds, async API, `PluginStorage`, error codes and data formats above; it updates the user guide for install, permission confirmation, settings pages, node actions, disable/revoke and uninstall. No code tests; verify links and `cargo metadata --locked --no-deps`.

A5 is explicitly out of scope; do not start it in this wave plan.

## 5. UI (A4)

### 5.1 Screens and components

- `plugins` home route (`PluginsView`): `PageScaffold::new("plugins-page").width(PageWidth::Wide)` with title `plugins.title`, an `Install plugin` primary action, `SimpleTable` of installed plugins, `EmptyState` for zero plugins, `InlineAlert` for capability unavailable, and a legacy section with `StatusBadge` rows. Reuse `action_button`, `InlineAlert`, `StatusBadge`, `SimpleTable`, `TableColumn`, `TableRow`, `EmptyState`, `AppMenu`, `AppMenuItem`, `Switch`, `AppDialog`, `DialogActions`, `DialogVariant`.
- `settings-plugins` route (`PluginsSettingsPage`): reuse the existing settings scroll container, `surface_card(cx)`, `SectionHeader`, `PageScaffold` header, `InlineAlert`, `StatusBadge`, `EmptyState`. A left list of plugins and a right declarative panel rendered by `PluginUiElements`. Configuration availability is independent of project state.
- Install dialog: `AppDialog::new("plugin-install-confirm").variant(DialogVariant::Form).size(DialogSize::Large)`, title `plugins.install_confirm_title`, body `plugins.permission.<code>` lines with `PermissionLine` params, cancel `shell.action.cancel`, primary `plugins.install_confirm`.
- Uninstall dialog: `AppDialog::new("plugin-uninstall-confirm").variant(DialogVariant::Destructive)`, names `{name} {version}`, body `plugins.uninstall_body`, optional `plugins.delete_data` switch, separate `plugin-purge-confirm` for permanent deletion, focus restored to the trigger on cancel.
- Node menu: `node_menu` appends plugin items after the built-in group/arrange/delete/copy items; only actions permitted for the current node media type and live grants; selecting calls `AppHandle::invoke_plugin_node_action`. No new menu primitive.
- Node status: one `StatusBadge` per active plugin status in the semantic card meta row, id `("plugin-status", plugin_id, address)`; a cancel `icon_button` when `cancellable`; read-only and transient.

Stable `ElementId`s: `plugins-page`, `plugins-install`, `plugins-list`, `plugins-empty`, `plugins-unavailable`, `plugin-row-{id}`, `plugin-enable-{id}`, `plugin-configure-{id}`, `plugin-revoke-{id}`, `plugin-uninstall-{id}`, `plugin-install-confirm`, `plugin-install-permissions`, `plugin-install-cancel`, `plugin-install-primary`, `plugin-uninstall-confirm`, `plugin-uninstall-primary`, `plugin-purge-confirm`, `settings-plugins-page`, `settings-plugin-list`, `settings-plugin-tab-{id}`, `settings-plugin-tree-{id}`, `settings-plugin-error-{id}`, `settings-plugin-retry-{id}`, `plugin-ui-{plugin}-{node}`, `plugin-status-{plugin}-{address}`.

### 5.2 i18n keys

Add to `crates/ui/locales/plugins.yml` (en / zh-CN):

| Key | en | zh-CN |
| --- | --- | --- |
| `plugins.title` | Plugins | 插件 |
| `plugins.install` | Install plugin | 安装插件 |
| `plugins.install_confirm_title` | Install {name} {version}? | 安装 {name} {version}？ |
| `plugins.permissions_title` | Permissions | 权限 |
| `plugins.permission.network` | Send network requests to {origin} | 向 {origin} 发送网络请求 |
| `plugins.permission.node_read` | Read the node you invoke | 读取你调用的节点 |
| `plugins.permission.node_status` | Show status on nodes | 在节点上显示状态 |
| `plugins.permission.node_output` | Write outputs into the project | 将输出写入项目 |
| `plugins.permission.browser_control` | Control browser tabs on {origin} | 控制 {origin} 上的浏览器标签页 |
| `plugins.permission.browser_external` | Open external pages on {origin} | 打开 {origin} 上的外部页面 |
| `plugins.permission.browser_signin` | Use pages signed in on {origin} | 使用 {origin} 上已登录的页面 |
| `plugins.permission.browser_attach` | Attach files to browser pages | 向浏览器页面上传文件 |
| `plugins.permission.browser_capture` | Capture browser downloads | 捕获浏览器下载 |
| `plugins.empty_title` | No plugins installed | 尚未安装插件 |
| `plugins.empty_body` | Install a .ofplugin package to add settings pages and node actions. | 安装 .ofplugin 包即可添加设置页和节点操作。 |
| `plugins.unavailable` | Plugin support is unavailable in this build. | 此版本不支持插件。 |
| `plugins.enabled` | Enabled | 已启用 |
| `plugins.disabled` | Disabled | 已停用 |
| `plugins.state.pending` | Pending | 等待中 |
| `plugins.state.active` | Active | 运行中 |
| `plugins.state.draining` | Stopping | 正在停止 |
| `plugins.state.faulted` | Faulted | 已故障 |
| `plugins.configure` | Configure | 配置 |
| `plugins.revoke` | Revoke permissions | 撤销权限 |
| `plugins.uninstall` | Uninstall | 卸载 |
| `plugins.uninstall_body` | Removes the plugin and its permissions. Settings, credentials, and project assets are kept. | 移除插件及其权限。设置、凭据和项目资产会保留。 |
| `plugins.delete_data` | Also delete plugin settings and credentials | 同时删除插件设置和凭据 |
| `plugins.legacy_title` | Incompatible legacy plugins | 不兼容的旧版插件 |
| `plugins.legacy_body` | JavaScript nodes, tools, and extensions are not run. Migrate them to a Wasm plugin. | JavaScript 节点、工具和扩展不会运行。请迁移到 Wasm 插件。 |
| `plugins.settings_unavailable` | This plugin does not provide a settings page. | 此插件没有设置页。 |
| `plugins.settings_error` | The plugin returned an invalid settings page. | 插件返回了无效的设置页。 |
| `plugins.node_menu.section` | Plugin actions | 插件操作 |
| `plugins.node_status.cancel` | Cancel | 取消 |

Add to `crates/ui/locales/errors.yml`: `error.plugins.invalid_package`, `error.plugins.incompatible_version`, `error.plugins.not_newer`, `error.plugins.permission_denied`, `error.plugins.capability_unavailable`, `error.plugins.resource_limit`, `error.plugins.trap`, `error.plugins.timeout`, `error.plugins.cancelled`, `error.plugins.legacy_unsupported`, `error.plugins.invalid_ui`, `error.plugins.stale_handle`, `error.plugins.config_conflict`. Add to `crates/ui/locales/settings_general.yml`: `settings.plugins.title`, `settings.plugins.description`, `settings.plugins.empty`, replacing the old unavailable copy. Add to `crates/ui/locales/canvas_nodes.yml`: `canvas.semantic.node_menu.plugins` and `canvas.semantic.node_status.plugins`.

### 5.3 Snapshot invocations

The harness must install `plugins::test_support::INTERACTIVE_MINIMAL` before captures and seed a node action on the sample semantic node. Exact commands:

```sh
cargo run -p ui --example ui_snapshot -- --routes plugins,settings-plugins --overlays plugin-install-confirm,plugin-uninstall-confirm,canvas-node-context-menu --modes light,dark --locale zh-CN --out /tmp/openflow-snap/plugins-zh-1280
cargo run -p ui --example ui_snapshot -- --routes plugins,settings-plugins --overlays plugin-install-confirm,plugin-uninstall-confirm,canvas-node-context-menu --modes light,dark --locale en --out /tmp/openflow-snap/plugins-en-1280
cargo run -p ui --example ui_snapshot -- --routes plugins,settings-plugins --overlays plugin-install-confirm,plugin-uninstall-confirm,canvas-node-context-menu --modes light,dark --locale zh-CN --size 960x700 --out /tmp/openflow-snap/plugins-zh-960
cargo run -p ui --example ui_snapshot -- --routes plugins,settings-plugins --overlays plugin-install-confirm,plugin-uninstall-confirm,canvas-node-context-menu --modes light,dark --locale en --size 960x700 --out /tmp/openflow-snap/plugins-en-960
```

This is all eight combinations of Light/Dark x zh-CN/en x 1280x800/960x700. Compare against `docs/design/SCREENS.md` and `REVIEW_CHECKLIST.md`; verify focus restoration on cancel, long labels at 960, empty and unavailable states, and that cancel does not call `app`.

## 6. Risks and final integration

### Risks

1. Wasmtime 48.0.11 is not in the local lock or registry. Feature metadata and docs.rs confirm the feature names and bindgen flags, but generated accessor names, `add_to_linker` naming and error classes are compile-unverified. D2's spike must finish before T4 starts; keep every Wasmtime symbol in `runtime.rs`.
2. The checked-in component fixtures require a one-time wasm32 build and `wasm-tools` on the fixture-generation host. Tests never build them, but the commit must contain the three binaries; if they are absent, T2/T4 cannot pass. T2's regeneration script and guest sources are the source of truth.
3. Hand-built WAT negative fixtures may be rejected by the `wat` parser. Keep them tiny; if a fixture fails to parse, replace it with a checked-in generated component rather than weakening the ABI test.
4. `zip` may accept a multi-volume archive that the EOCD scan misses. The explicit EOCD disk-number scan and the tests exist because the crate API does not expose disk numbers.
5. Cancelling an async Wasmtime call can leave the Store unusable. The design always drops the Store on cancellation/timeout/trap and marks the generation `Faulted`; never continue using it.
6. The app/plugin service has a reference-cycle risk. `PluginService` must hold `Weak<Shared>` (or no `AppHandle`) and receive `AppHandle` only as a method argument; `Shared` owns `Arc<PluginService>`.
7. Adding Wasmtime changes `Cargo.lock` substantially and increases build time and disk use. Do not run workspace-wide `cargo update`; build only `-p plugins`/`-p app` first.
8. Snapshot determinism depends on a deterministic fixture tree and pinned locale/clock. The fixture must not read time, random, locale or filesystem.
9. `AppHandle::plugin_http_request` changes signature and breaks `crates/app/tests/connectors_tools.rs`; T5 owns the update.
10. UI text-input state cannot be created in `render`. `PluginUiElements::sync` is the only creation point; a missed sync shows a stale or empty input.
11. A4 scope does not include a full node-status card redesign; D4 must place the status badge without changing the data contract or the `TaskState`/`RunBarPhase` semantics.
12. T7 is documentation-only but required by the repository rule that user-facing changes update both `docs/user-guide/en/` and `docs/user-guide/zh-CN/`.

### Final integration commands

| Command | Tag |
| --- | --- |
| `cargo fmt --check` | portable |
| `cargo metadata --locked --no-deps --format-version 1` | portable |
| `cargo test -p plugins --test contracts --test manifest --test package --test ui_schema` | portable; host-bound: needs the checked-in components and `wat` parser |
| `cargo test -p plugins --test runtime` | host-bound: Wasmtime/Cranelift on x86_64/aarch64 Linux/macOS |
| `cargo test -p plugins` | host-bound: same as above |
| `cargo test -p app --test plugins_runtime` | portable with fake ports/credentials; host-bound: OS keyring is not used |
| `cargo test -p workspace --test settings --test operations` | portable |
| `cargo test -p ui --test plugin_ui --test style_hygiene --test i18n --test semantic_canvas` | host-bound: text shaping/fonts, no GPU needed for these tests |
| `cargo clippy --workspace --all-targets --all-features -- --deny warnings` | host-bound: full Wasmtime/Cranelift/GPUI build; Linux/macOS |
| `cargo test --workspace` | host-bound: full suite, includes GPUI/wgpu and connector tests; not offline |
| `cargo run -p ui --example ui_snapshot -- ...` (the four commands in 5.3) | host-bound: wgpu Vulkan or Metal, Linux lavapipe, CJK fonts (`fonts-noto-cjk`) |

The integration tester runs targeted `cargo check -p plugins` and `cargo check -p app` after each wave, then the full list before merge. Record every skipped command and why; a passing build is not a passing test.
