What I did: I added a compiling and running Wasmtime 48.0.11 component spike in `crates/plugins` with settings-page and node-action worlds, offline WAT plus `wit-component` fixtures, and 9 passing tests covering async host imports, async exports, unknown-import rejection, fuel, epoch interruption, ResourceLimiter refusal, and traps. What I found: several exact API shapes differ from what a reader of `docs/proposals/plugin-system/01-plugin-kernel.md` would assume, listed below, most importantly the type-only `openflow:plugin/types` import, the per-interface export getters, and the direction-dependent canonical-ABI return pointer. What is left: nothing on this task; the branch is pushed as `ddd9a71de0c3849219dcd81b14092fefa7d175a9` on `fleet/plugin-a/spike`, `target/debug` was deleted, and the only follow-up is reconciling the spike's subset world names with D1's final `interactive-plugin` / `media-provider-plugin` split.

## Dependency lines and features

Workspace `Cargo.toml`:

```toml
wasmtime = { version = "=48.0.11", default-features = false, features = ["async", "component-model", "cranelift", "runtime", "std"] }
wat = "=1.264.0"
wit-component = "=0.254.2"
wit-parser = "=0.254.2"
```

`crates/plugins/Cargo.toml`:

```toml
[dependencies]
logging.workspace = true
types.workspace = true
wasmtime.workspace = true

[dev-dependencies]
tokio.workspace = true
wat.workspace = true
wit-component.workspace = true
wit-parser.workspace = true
```

Feature reasons, confirmed with `cargo tree -e features`:

- `async`: Rust async host imports and async export calls, and enables the generated `*_async` call methods; it also implies `runtime`.
- `component-model`: component API, `bindgen!`, component validation and `Component::new`.
- `cranelift`: the native compiler; it also implies `std`.
- `runtime`: Store/Engine runtime, listed explicitly even though `async` implies it.
- `std`: host standard library, listed explicitly even though `cranelift` implies it.
- No default features: defaults would also enable `gc`, `wat`, `pooling-allocator`, `parallel-compilation`, `component-model-async`, debug/coredump/profile features.
- `component-model-async` is not needed: that feature is for WIT `async func`, `stream`, `future`, and `error-context`; the proposal's WIT is synchronous and only the Rust host side is async.
- `anyhow` is not needed: generated bindings use `wasmtime::Result`/`wasmtime::Error`, which are available without the feature. I removed `anyhow` and rebuilt to confirm.
- `Cargo.lock` only adds the wasmtime tree plus version disambiguation for the existing `addr2line`/`gimli` entries; no existing dependency version changed.

## Exact bindgen! invocations

Three invocations, one per world, in `crates/plugins/src/spike.rs`:

```rust
wasmtime::component::bindgen!({
    path: "wit",
    world: "settings-page-plugin",
    imports: { default: async | trappable },
    exports: { default: async },
});

wasmtime::component::bindgen!({
    path: "wit",
    world: "node-action-plugin",
    imports: { default: async | trappable },
    exports: { default: async },
});

wasmtime::component::bindgen!({
    path: "wit",
    world: "spike-fixture-plugin",
    imports: { default: async | trappable },
    exports: { default: async },
});
```

`path: "wit"` resolves `crates/plugins/wit/` from `CARGO_MANIFEST_DIR` in both the lib and integration-test crates. Generated world structs are `SettingsPagePlugin`, `NodeActionPlugin`, and `SpikeFixturePlugin`.

## WIT layout

`crates/plugins/wit/plugin.wit` has the two model worlds and the proposal's shared `types`-like records/interfaces, trimmed to what the spike uses:

- `settings-page-plugin`: `import host-core; export guest-lifecycle; export guest-ui;`
- `node-action-plugin`: `import host-node; export guest-lifecycle; export guest-node-actions;`
- `crates/plugins/wit/spike-fixture.wit` (test-only, same package `openflow:plugin@1.0.0`) adds `guest-fixture` and `spike-fixture-plugin` for `spin`, `grow`, and `trap`.

Assume D1 replaces or extends this with the full `interactive-plugin` and `media-provider-plugin` worlds, `host-http`, and `host-browser`. The test-only fixture world must not ship.

## WAT fixture recipe that worked

Build pipeline in `crates/plugins/tests/spike.rs`:

```rust
let (package, _files) = resolve.push_path(wit_path())?;
let world = resolve.select_world(&[package], Some(world_name))?;
let mut module = wat::parse_str(core_wat)?;
wit_component::embed_component_metadata(
    &mut module,
    &resolve,
    world,
    wit_component::StringEncoding::UTF8,
)?;
let bytes = wit_component::ComponentEncoder::default()
    .module(&module)?
    .validate(true)
    .encode()?;
Component::new(&engine, &bytes)?;
```

The core module must export `memory` named `memory` and `cabi_realloc` with `(param i32 i32 i32 i32) (result i32)`. Core export names are `<namespace>:<package>/<interface>@<version>#<function>`, for example `openflow:plugin/guest-ui@1.0.0#render-settings`. Core imports are grouped by the same interface name.

Key canonical-ABI rule: with `MAX_FLAT_RESULTS = 1`, an indirect guest **export** returns an `i32` pointer to a guest-owned return area in its results, while a guest **import** of an indirect result takes an extra `i32` retptr as its last parameter.

Settings component, including an async host import call and a JSON string return:

```wat
(module
  (import "openflow:plugin/host-core@1.0.0" "get-config"
    (func $get-config (param i32)))
  (import "openflow:plugin/host-core@1.0.0" "set-config"
    (func $set-config (param i32 i32 i32 i32 i32)))
  (memory (export "memory") 1)
  (global $heap (mut i32) (i32.const 4096))
  (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32)
    (local $pointer i32)
    (global.get $heap)
    (local.set $pointer)
    (global.set $heap (i32.add (global.get $heap) (local.get 3)))
    (local.get $pointer))
  (func (export "openflow:plugin/guest-lifecycle@1.0.0#activate") (result i32)
    (i32.store8 (i32.const 512) (i32.const 0))
    (i32.const 512))
  (func (export "openflow:plugin/guest-lifecycle@1.0.0#deactivate"))
  (func (export "openflow:plugin/guest-ui@1.0.0#render-settings") (result i32)
    (call $get-config (i32.const 512))
    (if (i32.eqz (i32.load8_u (i32.const 512)))
      (then
        (i32.store8 (i32.const 768) (i32.const 0))
        (i32.store (i32.const 772) (i32.load (i32.const 524)))
        (i32.store (i32.const 776) (i32.load (i32.const 528))))
      (else
        (i32.store8 (i32.const 768) (i32.const 1))
        (i32.store (i32.const 772) (i32.load (i32.const 516)))
        (i32.store (i32.const 776) (i32.load (i32.const 520)))
        (i32.store8 (i32.const 780) (i32.load8_u (i32.const 524)))))
    (i32.const 768))
  (func (export "openflow:plugin/guest-ui@1.0.0#on-settings-event") (param i32 i32) (result i32)
    (i32.store8 (i32.const 768) (i32.const 0))
    (i32.store (i32.const 772) (local.get 0))
    (i32.store (i32.const 776) (local.get 1))
    (i32.const 768)))
```

Node-action component calls the async host `set-status` import and returns an indirect success pointer:

```wat
(module
  (import "openflow:plugin/host-node@1.0.0" "read-input"
    (func $read-input (param i32 i32 i32)))
  (import "openflow:plugin/host-node@1.0.0" "set-status"
    (func $set-status (param i32 i32 i32 i32 i32 i32)))
  (import "openflow:plugin/host-node@1.0.0" "clear-status"
    (func $clear-status (param i32 i32 i32)))
  (memory (export "memory") 1)
  (global $heap (mut i32) (i32.const 4096))
  (data (i32.const 16) "running")
  (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32)
    (local $pointer i32)
    (global.get $heap)
    (local.set $pointer)
    (global.set $heap (i32.add (global.get $heap) (local.get 3)))
    (local.get $pointer))
  (func (export "openflow:plugin/guest-lifecycle@1.0.0#activate") (result i32)
    (i32.store8 (i32.const 512) (i32.const 0))
    (i32.const 512))
  (func (export "openflow:plugin/guest-lifecycle@1.0.0#deactivate"))
  (func (export "openflow:plugin/guest-node-actions@1.0.0#invoke")
    (param $action_pointer i32) (param $action_length i32)
    (param $node_pointer i32) (param $node_length i32)
    (param $media_type i32) (result i32)
    (call $set-status
      (local.get $node_pointer)
      (local.get $node_length)
      (i32.const 16)
      (i32.const 7)
      (i32.const 1)
      (i32.const 512))
    (if (i32.eqz (i32.load8_u (i32.const 512)))
      (then
        (i32.store8 (i32.const 768) (i32.const 0)))
      (else
        (i32.store8 (i32.const 768) (i32.const 1))))
    (i32.const 768)))
```

Fixture component for fuel, epoch, memory growth, and trap:

```wat
(module
  (memory (export "memory") 1)
  (global $heap (mut i32) (i32.const 4096))
  (data (i32.const 16) "resource_limit")
  (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32)
    (local $pointer i32)
    (global.get $heap)
    (local.set $pointer)
    (global.set $heap (i32.add (global.get $heap) (local.get 3)))
    (local.get $pointer))
  (func (export "openflow:plugin/guest-fixture@1.0.0#spin") (result i32)
    (loop
      (br 0))
    (unreachable))
  (func (export "openflow:plugin/guest-fixture@1.0.0#grow") (param $pages i32) (result i32)
    (if (i32.eq (memory.grow (local.get $pages)) (i32.const -1))
      (then
        (i32.store8 (i32.const 512) (i32.const 1))
        (i32.store (i32.const 516) (i32.const 16))
        (i32.store (i32.const 520) (i32.const 14))
        (i32.store8 (i32.const 524) (i32.const 0)))
      (else
        (i32.store8 (i32.const 512) (i32.const 0))
        (i32.store (i32.const 516) (i32.const 0))))
    (i32.const 512))
  (func (export "openflow:plugin/guest-fixture@1.0.0#trap")
    (unreachable)))
```

Unknown-import fixture, compiled as a raw component with `wat::parse_str`:

```wat
(component
  (import "example:unknown-host/api@9.9.9"
    (instance $unknown
      (export "secret" (func (result u32))))))
```

`Linker::instantiate_async` rejects it with an error containing `unknown-host`.

Canonical return-area layouts verified by the tests:

- `result<_, failure>`: `u8` discriminant at 0; ok is 0, err is 1.
- `result<string, failure>`: discriminant at 0, string pointer at 4, length at 8.
- `result<config, failure>`: discriminant at 0, `config.revision` pointer/length at 4/8, `config.json` pointer/length at 12/16.
- `result<u32, failure>`: discriminant at 0, `u32` at 4.
- `failure`: code pointer at 0, length at 4, `detail-key` option discriminant at 8, payload at 12.

## APIs that differ from the proposal's assumptions

1. **Every world also imports a type-only `openflow:plugin/types@1.0.0` instance.** `use types.{...}` makes the `types` interface part of the elaborated world import list, so the component type's imports are e.g. `["openflow:plugin/types@1.0.0", "openflow:plugin/host-core@1.0.0"]`. bindgen generates an empty `openflow::plugin::types::Host` trait; `add_to_linker` requires it. Each host state needs `impl ...::types::Host for HostState {}` in addition to the functional host trait. This is not called out in the WIT section of `01-plugin-kernel.md`.

2. **Export calls are per-interface getters, not methods on the world struct.** Generated accessors are `bindings.openflow_plugin_guest_lifecycle()`, `bindings.openflow_plugin_guest_ui()`, `bindings.openflow_plugin_guest_node_actions()`, and `bindings.openflow_plugin_guest_fixture()`, each returning `&exports::openflow::plugin::<interface>::Guest`. The calls are `call_activate`, `call_render_settings`, `call_on_settings_event`, `call_invoke`, `call_spin`, `call_grow`, `call_trap`. A2's "typed world calls" should say this.

3. **Epoch-enabled stores trap at instantiation unless a deadline is set first.** With `Config::epoch_interruption(true)` and no `Store::set_epoch_deadline`, `World::instantiate_async` failed with `wasm trap: interrupt`. Set a generous deadline at store creation (the spike uses 1,000,000 ticks) and reset the real per-call budget before each call. The proposal only mentions pairing `set_epoch_deadline(1)` with the callback.

4. **`Config::async_support` is a hidden deprecated no-op in 48.0.11.** Signature: `pub fn async_support(&mut self, _enable: bool) -> &mut Self`, marked `#[deprecated(note = "no longer has any effect")]`; calling it would fail `--deny warnings`. Async support comes from the `async` Cargo feature; do not call this method.

5. **Host trait result shape with `trappable` is `wasmtime::Result<Result<T, E>>`.** For `get-config: func() -> result<config, failure>` the generated trait method is:

```rust
fn get_config(&mut self)
    -> impl Future<Output = wasmtime::Result<Result<Config, Failure>>> + Send;
```

An `async fn` impl returning that inner result works. `Ok(Err(Failure { .. }))` delivers the WIT error to the guest; `Err(wasmtime::Error)` traps. `add_to_linker` requires `T: Send` for async worlds and `D::Data<'a>: Host + Send`. The generated `add_to_linker` is synchronous: `SettingsPagePlugin::add_to_linker::<T, D>(&mut linker, |state| state)` with `D = HasSelf<T>` for direct store data.

6. **`ResourceLimiter` exact shape.** It is `pub trait ResourceLimiter: Send`, with:

```rust
fn memory_growing(&mut self, current: usize, desired: usize, maximum: Option<usize>) -> wasmtime::Result<bool>;
fn table_growing(&mut self, current: usize, desired: usize, maximum: Option<usize>) -> wasmtime::Result<bool>;
fn memory_grow_failed(&mut self, error: wasmtime::Error) -> wasmtime::Result<()>;
fn table_grow_failed(&mut self, error: wasmtime::Error) -> wasmtime::Result<()>;
fn instances(&self) -> usize;
fn tables(&self) -> usize;
fn memories(&self) -> usize;
```

`Store::limiter` takes `impl FnMut(&mut T) -> &mut dyn ResourceLimiter + Send + Sync + 'static`. Returning `Ok(false)` makes `memory.grow` return `-1` rather than trapping, which the fixture asserts through a WIT failure code.

7. **Fuel and epoch API names.** `Config::consume_fuel(true)` and `Config::epoch_interruption(true)`; `Store::set_fuel(u64) -> wasmtime::Result<()>`, `Store::get_fuel() -> wasmtime::Result<u64>`, `Store::fuel_async_yield_interval(Option<u64>) -> wasmtime::Result<()>`, `Store::set_epoch_deadline(u64)`, `Store::epoch_deadline_callback(impl FnMut(StoreContextMut<T>) -> wasmtime::Result<UpdateDeadline> + Send + Sync + 'static)`, and `Engine::increment_epoch()`. `UpdateDeadline` is `wasmtime::UpdateDeadline::{Interrupt, Continue(u64), Yield(u64), YieldCustom(u64, Pin<Box<dyn Future<Output = ()> + Send>>)}`. Trap variants are `Trap::OutOfFuel`, `Trap::Interrupt`, and `Trap::UnreachableCodeReached`; classify with `error.downcast_ref::<Trap>()`.

8. **The proposal's wasm-tools pin is older than what Wasmtime 48.0.11 resolves.** Wasmtime 48.0.11 uses `wit-parser`/`wit-component` 0.254.2 (wasm-tools 1.254.2), not 1.248.0. The spike pins `wit-component` and `wit-parser` to `=0.254.2` so fixture metadata matches the host's parser exactly. `wit-bindgen 0.57.1` remains only as an existing lockfile/transitive dependency; the host code does not use it.

9. **`Config`/`Store` names used:** `Config::new()`, `Config::wasm_component_model(true)`, `Config::max_wasm_stack(1 MiB)`, `Engine::new(&config)`, `Component::new(&engine, &bytes)`, `Linker::new(&engine)`, `Linker::instantiate_async`, `World::instantiate_async`, and `HasSelf<T>` for the linker projection. `Component::new` accepts binary bytes; the spike does not enable Wasmtime's `wat` feature because `wat::parse_str` is a test-only dependency.

## Test summary

`cargo test -j 4 -p plugins --test spike` from a deleted `target/debug`: build 58.91 s wall (208.88 s CPU), tests 0.15 s.

```
running 9 tests
test unknown_import_is_rejected_by_the_linker ... ok
test guest_trap_is_reported_to_the_host ... ok
test fuel_stops_an_infinite_loop ... ok
test resource_limiter_refuses_memory_growth ... ok
test host_import_failure_is_visible_to_the_guest ... ok
test epoch_interruption_stops_an_infinite_loop ... ok
test settings_world_calls_async_host_import_and_returns_json ... ok
test node_action_world_calls_async_host_import_and_invokes_action ... ok
test fixture_components_import_and_export_only_declared_interfaces ... ok

test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.15s
```

Coverage details:

- Settings world: `activate`, `render-settings` calls async host `get-config` and returns the host's JSON, `on-settings-event` echoes its argument, `deactivate`.
- Node-action world: `activate`, `invoke("open-image", ...)` calls async host `set-status`, host records `("node-1", "running", true)`, `deactivate`.
- Host import returns `Ok(Err(Failure { code: "permission_denied" }))`; the guest receives the WIT failure and the test asserts the code, proving `trappable` error propagation separate from traps.
- Unknown component import fails to link with an error containing `unknown-host`.
- Fuel: 100,000 fuel, `Trap::OutOfFuel`.
- Epoch: `set_epoch_deadline(1)` plus `epoch_deadline_callback` reading an `AtomicBool` cancellation flag, a 20 ms ticker thread calling `Engine::increment_epoch`, `Trap::Interrupt`.
- ResourceLimiter: 2-page cap, `memory.grow 4` denied, guest returns failure code `resource_limit`.
- Trap: `unreachable`, `Trap::UnreachableCodeReached`.
- Component type inspection: settings imports exactly `openflow:plugin/types@1.0.0` and `openflow:plugin/host-core@1.0.0`; exports exactly `guest-lifecycle` and `guest-ui`; node-action imports `types` and `host-node`; exports `guest-lifecycle` and `guest-node-actions`; fixture exports only `guest-fixture`; no WASI imports.

`cargo clippy -j 4 -p plugins --all-targets -- --deny warnings` exits 0 after a 36.28 s cold check. `cargo fmt --check -p plugins` and `cargo metadata --locked --no-deps --format-version 1` pass. The only warnings are pre-existing Cargo manifest warnings emitted because the empty-shell crate declares unused `logging`/`types` dependencies and the workspace declares unused `previz`; they are not rustc or clippy warnings and do not affect the command's exit status.

## Fetch and build notes

The workspace had no wasmtime entries in `Cargo.lock` or the local cache. Direct `crates.io` downloads from this server were throttled and truncated (a 1 MiB `.crate` stalled at ~778 KiB in 120 s), so I temporarily pointed Cargo's sparse index and download source at `https://mirrors.ustc.edu.cn/crates.io-index/` in `~/.cargo/config.toml`; `cargo fetch` then completed in 55 s and resolved `wasmtime 48.0.11`. I removed that global config afterwards; the crates remain in the shared Cargo cache, so `cargo build --offline` can rebuild without network. `target/debug` reached 2.3 GB and was deleted; the worktree now has only `target/CACHEDIR.TAG` and `target/tmp` and the disk has 905 GB free.

## Commit

`ddd9a71de0c3849219dcd81b14092fefa7d175a9` on `fleet/plugin-a/spike`, pushed to `origin` and verified with `git ls-remote`. Files: `Cargo.toml`, `Cargo.lock`, `crates/plugins/Cargo.toml`, `crates/plugins/src/plugins.rs`, `crates/plugins/src/spike.rs`, `crates/plugins/tests/spike.rs`, `crates/plugins/wit/plugin.wit`, `crates/plugins/wit/spike-fixture.wit`.
