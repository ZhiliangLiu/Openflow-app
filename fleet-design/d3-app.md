Read the Sprint A kernel proposal, review, plugin/app module docs, and the current app and workspace code at 953e937f, then produced the A3 app-wiring design without changing files or running builds. The design fixes startup and shutdown order, Shared ownership, exact Rust signatures, storage layout, install/upgrade/rollback, capability-token binding to SemanticRunScope and SemanticCanvasView, project-switch revocation, owned files, acceptance tests, and every current-code disagreement with its resolution. What remains is coordinator reconciliation of the D1/D2/D4 type assumptions listed in section 0 and implementation under A3.

# D3: Sprint A step A3 — app wiring and semantic scope

Baseline verified: `git rev-parse HEAD` = `953e937f2c054e8778fd5e66cce025e7e4c1fa41`; worktree clean. No files created or edited, no builds or tests run.

## 0. Assumptions from sibling scopes

D3 consumes these names from `docs/proposals/plugin-system/01-plugin-kernel.md` and the A1/A2 rows. If D1 chooses different names, the coordinator maps at the one adapter seam; do not change the app contract names below.

- `plugins::PluginHost`, `plugins::HostConfig`, `plugins::PluginHandle`, `plugins::PluginScope`, `plugins::HostServices`, `plugins::PluginStorage`, `plugins::VerifiedPackage`, `plugins::PluginManifest`, `plugins::PermissionGrants`, `plugins::PluginError`, `plugins::ConfigDocument`, `plugins::NodeInput`, `plugins::NodeLease`, `plugins::HostEvent`, `plugins::UiTree`, `plugins::UiEvent`, `plugins::PluginId`, `plugins::PackageDigest`.
- `PluginHost::new(HostConfig) -> Result<Self, PluginError>`; `PluginHost::inspect(&self, package: &[u8]) -> Result<VerifiedPackage, PluginError>`; `PluginHost::load(&self, package: VerifiedPackage, grants: PermissionGrants) -> Result<PluginHandle, PluginError>` (may be async in A2); `PluginHost::unload(&self, handle: PluginHandle) -> Result<(), PluginError>`.
- `PluginScope` exposes `plugin_id()`, `package_digest()`, `instance()`, `purpose() -> HostCallPurpose`, `deadline() -> Instant`, `cancellation() -> &CancellationToken`. `HostCallPurpose` has at least `Activation` and `NodeAction`; app treats every other variant as a settings/provider call.
- `PluginHandle` exposes `manifest() -> &PluginManifest`, `render_settings(locale: &str, revision: u64, cancel: CancellationToken) -> Result<UiTree, PluginError>`, `settings_event(event_json: &str, cancel: CancellationToken) -> Result<UiTree, PluginError>`, `invoke_node_action(action: &str, input: NodeInput-adjacent ActionInput, cancel: CancellationToken) -> Result<(), PluginError>`, `notify_host_event(HostEvent) -> Result<(), PluginError>`, `deactivate() -> Result<(), PluginError>`.
- `VerifiedPackage` keeps the manifest, digest, and validated `i18n` dictionaries alive after the raw bytes are dropped; it exposes `manifest()`, `digest()`, and `localized_text(locale: &str, key: &str) -> Option<&str>` with the runtime-locale → base-language → `en` fallback. If A1 exposes only a dictionary map, app wraps it in a private `PluginTextResolver`.
- `ConfigDocument` is `{ revision: String, json: String }`, matching the WIT `config` record. `PermissionGrants` serializes canonically and exposes `allows_node_read(media)`, `allows_node_status(media)`, `canonical_permissions() -> Vec<String>`.
- Offline fixtures from A1/A2/D2 are assumed at `crates/plugins/tests/fixtures/{settings_page,node_action,node_action_wait,upgrade_activate_fault}.ofplugin`. App tests reference those paths with `include_bytes!`; if D2 names them differently, only the test constants change.

D4 assumptions: `ui` receives `app` re-exported `plugins::UiTree` / `plugins::UiEvent`, renders cached `PluginSettingsView` snapshots, and calls `AppHandle` on events. D4 must add explicit `AppEvent` arms; the current `crates/ui/src/state/app_state.rs:260` wildcard silently ignores new variants.

## 1. Startup, Shared ownership, and shutdown

### 1.1 Current anchors

- Logging init: `crates/app/src/startup.rs:31-39`.
- Lock directory resolution: `startup.rs:40-46`.
- Global settings and project registry: `startup.rs:47-57`.
- Semantic media port assembly: `startup.rs:61-66`, implemented by `crates/app/src/media_generation.rs:219-255::install_semantic_media_ports`.
- `Shared` construction and `AppHandle`: `startup.rs:78-117`.
- Remembered project restore: `startup.rs:130-151`.
- Application-started log: `startup.rs:152`.
- Shutdown: `startup.rs:164-196`.
- `Shared`/`State`: `crates/app/src/runtime.rs:16-57`.
- `State::emit`: `runtime.rs:82-89`.
- Project switch: `crates/app/src/project.rs:22-185`; project close: `project.rs:218-303`.

### 1.2 Shared ownership

Add one field to `Shared` next to `media`/`agent`:

```rust
pub(crate) struct Shared {
    ...
    pub(crate) media: Arc<crate::media_generation::MediaCoordinator>,
    pub(crate) plugins: Arc<crate::plugins_runtime::PluginCoordinator>,
    pub(crate) pose_studio: Arc<crate::pose_studio::PoseStudioCoordinator>,
    ...
}
```

`PluginCoordinator` is `Send + Sync`; it is not inside `State`, so no long async work runs under the global state mutex. `State` is unchanged. `AppHandle` remains `Arc<Shared>`; `AppHandle::state()` (`runtime.rs:129-135`) stays the only state accessor.

### 1.3 Startup order

Insert the plugin lease acquisition between lock-directory resolution and settings open, matching the proposal's order:

| Step | Function and anchor | Action |
|---|---|---|
| 1 | `startup.rs:40-46` | Resolve `lock_directory`; if resolution failed, keep `lock_error`. |
| 2 | new, `startup.rs` after line 46 | `let plugin_storage = if lock_error.is_none() { PluginDataStorage::open(&config.data_directory, &lock_directory).await } else { Err(app_error("app.lock_directory_unavailable")) };` This opens the data-directory `WorkspaceRoot` and takes the `ProjectEditLease` in the `plugins` lock namespace. Lease held across startup. |
| 3 | `startup.rs:47-57` | Read global settings and project registry. |
| 4 | `startup.rs:61-66` | `install_semantic_media_ports` remains exactly where it is; it only supplies the facts backend and clip materializer and has no plugin dependency. |
| 5 | `startup.rs:78-117` | Construct `Shared { ..., plugins: Arc::new(PluginCoordinator::new()) }`; the coordinator has no I/O yet. |
| 6 | `startup.rs:130-151` | Restore the remembered project. |
| 7 | new, `startup.rs` between line 151 and line 152 | `if let Err(error) = handle.0.plugins.start(&handle, plugin_storage).await { handle.state().capability_unavailable(error); }` This is the business publication step: read `plugins/registry.json`, re-inspect each enabled package, create per-generation host bindings, call `PluginHost::load`, publish generations, sweep unreferenced candidate packages. |
| 8 | `startup.rs:152` | `logging::info!("application started")` after plugin publication. |

`PluginCoordinator::start` never aborts application startup: a corrupt registry or one failed plugin records `CapabilityUnavailable` and/or a `Faulted` entry, while the rest of the app runs. Fatal storage/lease failure makes only the plugin API unavailable; `legacy_plugin_inventory` still works because it is read-only.

The proposal phrase "during business port assembly" is satisfied by step 7 being the post-restore assembly step. `PlatformPorts` is immutable after `Shared` construction and has no plugin slot; the coordinator is a direct `Shared` dependency, and `HostServices`/`PluginStorage` are kernel ports implemented by app adapters (see `docs/architecture/modules/app.md:91`). If the coordinator wants plugin startup literally before project restore, move step 7 before step 6; nothing in the load path needs project state.

### 1.4 Shutdown order

Restructure `App::shutdown` so teardown always runs and plugin resources stop before agent/media and before the final log flush:

```rust
pub async fn shutdown(&mut self) -> Result<FlushOutcome, AppError> {
    let close_result = self.handle.close(true).await;
    let handle = self.handle.clone();
    let teardown = self.handle.on_runtime(async move {
        handle.cancel_all_tasks_on_shutdown();
        handle.0.plugins.on_shutdown().await;
        handle.0.agent.on_shutdown().await;
        handle.0.media.on_shutdown().await;
        if let Err(error) = handle.close_connector_clients().await {
            logging::warn!(error.code = %error.code(), "connector clients shutdown failed");
        }
        Ok(())
    }).await;
    close_result?;
    teardown?;
    ...
}
```

Exact behavior:

1. `close(true)` at `startup.rs:165` closes the project. Add `self.0.plugins.on_project_closed(closed_project_id).await` at `project.rs:292` beside agent/media. That synchronously revokes all node leases and statuses for the project before new work can register.
2. `cancel_all_tasks_on_shutdown` (`startup.rs:169`) cancels app tasks; node-action tasks hold leases that `plugins.on_shutdown` also revokes.
3. `PluginCoordinator::on_shutdown` marks shutting down, removes every lease/status without emitting events, calls `PluginHost::unload` per active generation with a 500 ms per-plugin budget, logs failures, and drops `PluginDataStorage` so the data-directory lease is released.
4. Agent, media, connector shutdown follow, then log flush at `startup.rs:181-195`.

Note: `close_inner` sets `state.events = None` at `project.rs:281-283` on shutdown, so plugin teardown must not depend on `AppEvent` delivery; it only mutates coordinator state.

### 1.5 Project switch and close hooks

In `switch_project`, after the new project opens and before the state replacement:

```rust
if let Some(previous_id) = previous_id {
    self.0.plugins.invalidate_project(previous_id);
    self.invalidate_project_interactions(previous_id);
    self.0.agent.on_project_closed(previous_id).await;
    self.0.media.on_project_closed(previous_id).await;
    self.0.plugins.on_project_closed(previous_id).await;
}
```

`invalidate_project` is synchronous and removes leases/statuses immediately; `on_project_closed` is async only for best-effort `HostEvent::NodeCancelled` delivery with a 500 ms overall budget. `close_inner` calls the same pair at `project.rs:291-293`. `close_project_discarding_unsaved` (`project_library.rs:296-300`) goes through `close_inner`, so it is covered.

`freeze_project` (`project.rs:305-307`) already sets `closing = true`; every plugin host call checks `State::available()` (`runtime.rs:96-101`) and fails with `app.shutdown_in_progress`, mapped to `plugins.cancelled`/`plugins.stale_handle`. This closes the window between project close and the async revocation.

## 2. Rust signatures

### 2.1 App contract types (`crates/app/src/contracts.rs`)

Add near the other contract types and re-export through `pub use contracts::*` (`app.rs:40`):

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PluginGeneration(u64);

impl PluginGeneration {
    pub fn value(self) -> u64;
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PluginInstallTicket {
    token: String,
    plugin: plugins::PluginId,
    digest: plugins::PackageDigest,
    version: semver::Version,
    expires_at: std::time::Instant,
}

impl PluginInstallTicket {
    pub fn plugin(&self) -> &plugins::PluginId;
    pub fn digest(&self) -> &plugins::PackageDigest;
    pub fn version(&self) -> &semver::Version;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PluginNodeMediaType {
    Image,
    Video,
    Audio,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginNodeActionSummary {
    pub fn id(&self) -> &str;
    pub fn label(&self) -> &str;
    pub fn node_types(&self) -> &[PluginNodeMediaType];
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginInspection {
    pub fn plugin(&self) -> &plugins::PluginId;
    pub fn name(&self) -> &str;
    pub fn version(&self) -> &semver::Version;
    pub fn world(&self) -> &str;
    pub fn wit_version(&self) -> &str;
    pub fn digest(&self) -> &plugins::PackageDigest;
    pub fn permissions(&self) -> &[String];
    pub fn settings_page(&self) -> bool;
    pub fn node_actions(&self) -> &[PluginNodeActionSummary];
    pub fn retained_config(&self) -> bool;
    pub fn retained_packages(&self) -> &[plugins::PackageDigest];
    pub fn ticket(&self) -> &PluginInstallTicket;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginInstallRequest {
    ticket: PluginInstallTicket,
    approve_permissions: bool,
    rebind_retained_config: bool,
}

impl PluginInstallRequest {
    pub fn new(ticket: PluginInstallTicket) -> Self;
    pub fn approve_permissions(mut self) -> Self;
    pub fn rebind_retained_config(mut self, rebind: bool) -> Self;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum PluginRuntimeStatus {
    Active,
    Inactive,
    Faulted { error: AppError },
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct InstalledPlugin {
    pub fn plugin(&self) -> &plugins::PluginId;
    pub fn name(&self) -> &str;
    pub fn version(&self) -> &semver::Version;
    pub fn world(&self) -> &str;
    pub fn digest(&self) -> &plugins::PackageDigest;
    pub fn enabled(&self) -> bool;
    pub fn generation(&self) -> PluginGeneration;
    pub fn installed_at_ms(&self) -> u64;
    pub fn permissions(&self) -> &[String];
    pub fn settings_page(&self) -> bool;
    pub fn node_action_count(&self) -> usize;
    pub fn status(&self) -> &PluginRuntimeStatus;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginInventory {
    pub fn generation(&self) -> PluginGeneration;
    pub fn plugins(&self) -> &[InstalledPlugin];
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginEnableRequest {
    pub fn new(plugin: plugins::PluginId, expected: PluginGeneration, enabled: bool) -> Self;
    pub fn plugin(&self) -> &plugins::PluginId;
    pub fn expected(&self) -> PluginGeneration;
    pub fn enabled(&self) -> bool;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginRevokeRequest {
    pub fn new(plugin: plugins::PluginId, expected: PluginGeneration) -> Self;
    pub fn plugin(&self) -> &plugins::PluginId;
    pub fn expected(&self) -> PluginGeneration;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginUninstallRequest {
    pub fn new(plugin: plugins::PluginId, expected: PluginGeneration) -> Self;
    pub fn plugin(&self) -> &plugins::PluginId;
    pub fn expected(&self) -> PluginGeneration;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginUninstallReport {
    pub fn plugin(&self) -> &plugins::PluginId;
    pub fn generation(&self) -> PluginGeneration;
    pub fn retained_config(&self) -> bool;
    pub fn retained_packages(&self) -> &[plugins::PackageDigest];
    pub fn credentials_retained(&self) -> bool;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginDeletionTarget {
    plugin: plugins::PluginId,
    generation: PluginGeneration,
    packages: Vec<plugins::PackageDigest>,
    config_revision: Option<String>,
}

impl PluginDeletionTarget {
    pub fn plugin(&self) -> &plugins::PluginId;
    pub fn packages(&self) -> &[plugins::PackageDigest];
    pub fn config_revision(&self) -> Option<&str>;
    pub fn confirmed_by_user(self) -> PluginDeletionApproval;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginDeletionApproval {
    ...
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginSettingsQuery {
    pub fn new(plugin: plugins::PluginId, generation: PluginGeneration, locale: String) -> Self;
    pub fn plugin(&self) -> &plugins::PluginId;
    pub fn generation(&self) -> PluginGeneration;
    pub fn locale(&self) -> &str;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginSettingsView {
    pub fn plugin(&self) -> &plugins::PluginId;
    pub fn generation(&self) -> PluginGeneration;
    pub fn revision(&self) -> u64;
    pub fn tree(&self) -> &std::sync::Arc<plugins::UiTree>;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginSettingsEvent {
    pub fn new(plugin: plugins::PluginId, generation: PluginGeneration, revision: u64, event: plugins::UiEvent) -> Self;
    pub fn plugin(&self) -> &plugins::PluginId;
    pub fn generation(&self) -> PluginGeneration;
    pub fn revision(&self) -> u64;
    pub fn event(&self) -> &plugins::UiEvent;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginNodeAction {
    pub fn plugin(&self) -> &plugins::PluginId;
    pub fn generation(&self) -> PluginGeneration;
    pub fn action(&self) -> &str;
    pub fn label(&self) -> &str;
    pub fn accessibility_label(&self) -> &str;
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PluginNodeLease(String);

impl PluginNodeLease {
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginNodeActionRequest {
    pub fn new(
        plugin: plugins::PluginId,
        generation: PluginGeneration,
        action: String,
        canvas: WorkspacePath,
        canvas_revision: FileRevision,
        node: SymbolId,
    ) -> Self;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginNodeStatus {
    pub fn plugin(&self) -> &plugins::PluginId;
    pub fn generation(&self) -> PluginGeneration;
    pub fn project(&self) -> &ProjectEpoch;
    pub fn canvas(&self) -> &WorkspacePath;
    pub fn node(&self) -> &SymbolId;
    pub fn lease(&self) -> &PluginNodeLease;
    pub fn label(&self) -> &str;
    pub fn cancellable(&self) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LegacyPluginType {
    Node,
    Tool,
    Extension,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct LegacyPluginEntry {
    pub fn name(&self) -> &str;
    pub fn plugin_type(&self) -> LegacyPluginType;
    pub fn enabled(&self) -> bool;
    pub fn installed_at_ms(&self) -> Option<u64>;
    pub fn error_code(&self) -> &'static str; // "plugins.legacy_unsupported"
}
```

Re-export only the stable identity types from `plugins`: `pub use plugins::{PackageDigest, PluginId};`. Do not re-export `PluginError`; app maps it to `AppError`.

### 2.2 `AppHandle` methods (`crates/app/src/plugins_runtime.rs`)

```rust
impl AppHandle {
    pub fn plugin_inventory(&self) -> Result<PluginInventory, AppError>;

    pub async fn inspect_plugin_package(
        &self,
        path: PathBuf,
        locale: String,
        cancel: CancellationToken,
    ) -> Result<PluginInspection, AppError>;

    pub async fn confirm_plugin_install(
        &self,
        request: PluginInstallRequest,
        cancel: CancellationToken,
    ) -> Result<InstalledPlugin, AppError>;

    pub async fn set_plugin_enabled(
        &self,
        request: PluginEnableRequest,
    ) -> Result<InstalledPlugin, AppError>;

    pub async fn revoke_plugin_grants(
        &self,
        request: PluginRevokeRequest,
    ) -> Result<InstalledPlugin, AppError>;

    pub async fn uninstall_plugin(
        &self,
        request: PluginUninstallRequest,
    ) -> Result<PluginUninstallReport, AppError>;

    pub async fn plugin_deletion_target(
        &self,
        plugin: &plugins::PluginId,
    ) -> Result<PluginDeletionTarget, AppError>;

    pub async fn delete_plugin_data(
        &self,
        approval: PluginDeletionApproval,
    ) -> Result<(), AppError>;

    pub async fn legacy_plugin_inventory(&self) -> Result<Vec<LegacyPluginEntry>, AppError>;

    pub async fn plugin_settings_view(
        &self,
        query: PluginSettingsQuery,
        cancel: CancellationToken,
    ) -> Result<PluginSettingsView, AppError>;

    pub async fn plugin_settings_event(
        &self,
        event: PluginSettingsEvent,
        cancel: CancellationToken,
    ) -> Result<PluginSettingsView, AppError>;

    pub fn plugin_node_actions(
        &self,
        node: &SymbolId,
        locale: &str,
    ) -> Result<Vec<PluginNodeAction>, AppError>;

    pub fn plugin_node_statuses(
        &self,
        canvas: &WorkspacePath,
        locale: &str,
    ) -> Vec<PluginNodeStatus>;

    pub fn invoke_plugin_node_action(
        &self,
        request: PluginNodeActionRequest,
        cancel: CancellationToken,
    ) -> Result<TaskHandle<()>, AppError>;

    pub fn cancel_plugin_node_action(
        &self,
        lease: &PluginNodeLease,
    ) -> Result<(), AppError>;

    pub fn cancel_plugin_node_status(
        &self,
        lease: &PluginNodeLease,
    ) -> Result<(), AppError>;
}
```

Rules:

- Async methods clone the handle and run through `self.on_runtime` (`runtime.rs:183-188`), as `AppHandle::settings` does at `startup.rs:220-237`.
- `plugin_inventory`, `plugin_node_actions`, `plugin_node_statuses`, `invoke_plugin_node_action`, and both cancel methods are synchronous O(1) reads/registrations with no I/O; they may acquire `Shared.state` and the coordinator `RwLock` briefly but never hold either across an await.
- `plugin_inventory` returns the cached inventory sorted by `PluginId`; `generation` is the global inventory generation. No plugin state is added to `AppSnapshot`; UI subscribes first (`runtime.rs:141-168`), then calls `plugin_inventory`, and calls it again on `PluginsChanged`.
- `inspect_plugin_package` reads the user-selected file exactly once with a 20 MiB cap, rejects non-regular and symlink entries, computes SHA-256 with `crate::adapters::attachment_store::sha256_hex`, passes the bytes to `PluginHost::inspect`, and requires `verified.digest()` to equal the computed digest. It stores `{bytes: Arc<[u8]>, verified, inspection, created_at}` in the pending map keyed by the ticket token; at most 4 pending tickets, expired ones purged on every inspect. The ticket is returned inside the inspection.
- `confirm_plugin_install` removes the pending entry before doing anything else, so a ticket is single-use even on failure. Expired or missing ticket → `plugins.stale_handle`. `approve_permissions == false` → `plugins.permission_denied` and no write. Installation uses the stored bytes, never the original path.
- `set_plugin_enabled(true)` on a revoked plugin whose `approved_permissions` is empty returns `plugins.permission_denied`; re-approval is a new inspect/confirm cycle.
- `cancel_plugin_node_action` and `cancel_plugin_node_status` both revoke host capabilities synchronously first (remove the lease and status), then cancel the token and spawn a bounded `HostEvent::NodeCancelled` notification. UI cancellation never waits for the guest.
- `delete_plugin_data` only accepts `PluginDeletionApproval`, which is constructible only by consuming `PluginDeletionTarget` via `confirmed_by_user`. This mirrors `workspace::operations::DeletionTarget::confirmed_by_user` (`crates/workspace/src/operations.rs:52-75`).

### 2.3 `PluginStorage` port (defined in `plugins`, implemented in app)

```rust
pub type PluginFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, PluginError>> + Send + 'a>>;

#[derive(Clone, Debug)]
pub struct PluginRegistryBlob {
    bytes: Vec<u8>,
    revision: Option<String>,
}

impl PluginRegistryBlob {
    pub fn new(bytes: Vec<u8>, revision: Option<String>) -> Self;
    pub fn bytes(&self) -> &[u8];
    pub fn revision(&self) -> Option<&str>;
}

#[derive(Clone, Debug, Default)]
pub struct RetainedPluginData {
    packages: Vec<PackageDigest>,
    config: Option<ConfigDocument>,
}

impl RetainedPluginData {
    pub fn packages(&self) -> &[PackageDigest];
    pub fn config(&self) -> Option<&ConfigDocument>;
}

pub trait PluginStorage: Send + Sync {
    fn read_registry(&self, cancel: &CancellationToken)
        -> PluginFuture<'_, Option<PluginRegistryBlob>>;

    fn write_registry(
        &self,
        bytes: &[u8],
        expected: Option<&str>,
        cancel: &CancellationToken,
    ) -> PluginFuture<'_, String>;

    fn read_package(
        &self,
        plugin: &PluginId,
        digest: &PackageDigest,
        cancel: &CancellationToken,
    ) -> PluginFuture<'_, Option<Vec<u8>>>;

    fn create_package(
        &self,
        plugin: &PluginId,
        digest: &PackageDigest,
        bytes: &[u8],
        cancel: &CancellationToken,
    ) -> PluginFuture<'_, ()>;

    fn delete_package(
        &self,
        plugin: &PluginId,
        digest: &PackageDigest,
        cancel: &CancellationToken,
    ) -> PluginFuture<'_, ()>;

    fn retained_data(
        &self,
        plugin: &PluginId,
        cancel: &CancellationToken,
    ) -> PluginFuture<'_, RetainedPluginData>;

    fn read_config(
        &self,
        plugin: &PluginId,
        digest: &PackageDigest,
        cancel: &CancellationToken,
    ) -> PluginFuture<'_, Option<ConfigDocument>>;

    fn write_config(
        &self,
        plugin: &PluginId,
        digest: &PackageDigest,
        expected: Option<&str>,
        json: &str,
        cancel: &CancellationToken,
    ) -> PluginFuture<'_, ConfigDocument>;

    fn delete_config(
        &self,
        plugin: &PluginId,
        digest: &PackageDigest,
        cancel: &CancellationToken,
    ) -> PluginFuture<'_, ()>;
}
```

`expected: None` means exclusive create; `Some(revision)` means overwrite only if the current file revision string matches. `read_registry` returns `None` only for `NotFound`.

`DataPluginStorage` implementation (`crates/app/src/adapters/plugin_host.rs`):

```rust
pub(crate) struct DataPluginStorage {
    workspace: Workspace,
    _lease: ProjectEditLease,
}

impl DataPluginStorage {
    pub(crate) async fn open(
        data_directory: &Path,
        lock_directory: &Path,
    ) -> Result<Self, AppError>;
}
```

Storage mapping:

| Data | Path | Write mode |
|---|---|---|
| Registry | `plugins/registry.json` | `CreateNew` when absent, otherwise `Overwrite { expected: Some(current) }`, `owner_only` |
| Package | `plugins/packages/<segment>/<digest>.ofplugin` | `CreateNew`, `owner_only`; existing identical bytes is success |
| Config | `plugins/config/<segment>/<digest>.json` | `CreateNew` or `Overwrite { expected: Some(current) }`, `owner_only` |

- `<digest>` is lowercase hexadecimal SHA-256, no prefix. `<segment>` is `PluginId::as_str()` when `WorkspacePath::parse("plugins/packages/<id>")` succeeds; otherwise `~` followed by the lowercase hex of the ID bytes. The registry always stores the canonical ID.
- Directory creation uses `Workspace::create_directory` (`crates/workspace/src/operations.rs:97-129`) for `plugins`, `plugins/packages/<segment>`, `plugins/config/<segment>`; `AlreadyExists` is success. `Workspace::write` requires the parent to exist (`crates/workspace/src/files.rs:882-902`), so this is mandatory.
- Conditional writes re-read the file to obtain the current `FileRevision` and `WorkspaceEntryKey`, compare the string to `expected`, then call `workspace.write_checked(path, bytes, WriteMode::Overwrite { expected: Some(current) }, &entry_key)`. `FileRevision` cannot be reconstructed from a string; never add a parser, always re-read. This mirrors `crates/app/src/adapters/automation_store.rs:63-97`.
- `create_package` on `AlreadyExists` reads the existing file and compares bytes; equal is success, different is `plugins.invalid_package`.
- `read_*` uses `Workspace::read_limited` with caps: package 20 MiB + 1, config 64 KiB + 1, registry 4 MiB. Overflow returns `plugins.resource_limit`.
- Deletes use `workspace.prepare_deletion(path, false).confirmed_by_user()` then `workspace.remove(approval)`; `NotFound` is success for idempotent permanent delete. Empty directories may remain.
- Error mapping: config CAS → `plugins.config_conflict`; registry CAS → `plugins.stale_handle`; permissions/unsupported → `plugins.capability_unavailable`; cancellation → `plugins.cancelled`; I/O → `plugins.capability_unavailable` with the source logged, never the path.

### 2.4 Registry schema

`plugins/registry.json`, `schema_version = 1`, pretty JSON plus trailing newline, entries sorted by ID, unknown fields preserved on round-trip:

```json
{
  "schema_version": 1,
  "plugins": [
    {
      "id": "example.preferences",
      "active_digest": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
      "version": "1.0.0",
      "enabled": true,
      "approved_permissions": {
        "network_origins": [],
        "node_read": ["image"],
        "node_status": ["image"],
        "node_output": [],
        "browser_control_origins": [],
        "browser_external_origins": [],
        "browser_signin_origins": [],
        "browser_attach": false,
        "browser_capture": false
      },
      "installed_at_ms": 1760000000000,
      "config_bound": true
    }
  ]
}
```

- `approved_permissions` is exactly `PermissionGrants`' canonical serialization from A1; app writes it verbatim.
- `config_bound` is an addition required to honor "retained config re-binds only after reinstall with explicit user confirmation" across restarts (see item 15 in section 6).
- Root and entry structs use `#[serde(flatten)] extra: Map<String, Value>` and preserve extras on write. A `schema_version` other than 1 makes plugin mutation unavailable (`plugins.capability_unavailable`); the file is never rewritten.
- A corrupt registry is preserved untouched and reported as `plugins.capability_unavailable`; no package/config/registry delete or rewrite happens until the user repairs it.
- The registry pointer defines the crash-recovery active version; packages not referenced by any entry are candidate garbage and may be swept.

### 2.5 `plugins_runtime.rs`

```rust
pub(crate) struct PluginCoordinator {
    shared: OnceLock<Weak<Shared>>,
    storage: OnceLock<Arc<DataPluginStorage>>,
    host: OnceLock<Arc<plugins::PluginHost>>,
    startup_error: StateMutex<Option<AppError>>,
    state: RwLock<PluginState>,
    registry_lock: tokio::sync::Mutex<()>,
    next_generation: AtomicU64,
    shutting_down: AtomicBool,
}

struct PluginState {
    generation: PluginGeneration,
    plugins: BTreeMap<plugins::PluginId, ActivePlugin>,
    bindings: HashMap<(plugins::PluginId, plugins::PackageDigest), Arc<ActivationBinding>>,
    leases: HashMap<PluginNodeLease, NodeLeaseEntry>,
    pending_installs: HashMap<String, PendingInstall>,
}

struct ActivePlugin {
    summary: InstalledPlugin,
    verified: Arc<plugins::VerifiedPackage>,
    handle: plugins::PluginHandle,
    binding: Arc<ActivationBinding>,
    settings: Arc<SettingsPageState>,
}

struct ActivationBinding {
    plugin: plugins::PluginId,
    digest: plugins::PackageDigest,
    generation: PluginGeneration,
    manifest: Arc<plugins::PluginManifest>,
    grants: plugins::PermissionGrants,
    config: tokio::sync::Mutex<PluginConfigState>,
    status: AtomicU8,
}

struct PluginConfigState {
    revision: String,
    json: String,
    bound: bool,
}

struct NodeLeaseEntry {
    lease: PluginNodeLease,
    plugin: plugins::PluginId,
    generation: PluginGeneration,
    action: String,
    project: ProjectEpoch,
    project_id: u64,
    read: SemanticReadToken,
    canvas: WorkspacePath,
    canvas_revision: FileRevision,
    canvas_snapshot_version: u64,
    node: SymbolId,
    node_revision: String,
    media_type: PluginNodeMediaType,
    deadline: Instant,
    cancel: CancellationToken,
    status: Option<NodeStatusEntry>,
}

struct NodeStatusEntry {
    label_key: String,
    cancellable: bool,
}

impl PluginCoordinator {
    pub(crate) fn new() -> Self;

    pub(crate) async fn start(
        &self,
        handle: &AppHandle,
        storage: Result<DataPluginStorage, AppError>,
    ) -> Result<(), AppError>;

    pub(crate) fn invalidate_project(&self, project_id: u64);
    pub(crate) async fn on_project_closed(&self, project_id: u64);
    pub(crate) async fn on_shutdown(&self);

    pub(crate) fn inventory(&self) -> Result<PluginInventory, AppError>;
    pub(crate) fn node_actions(
        &self,
        node: &SymbolId,
        locale: &str,
    ) -> Result<Vec<PluginNodeAction>, AppError>;
    pub(crate) fn node_statuses(
        &self,
        canvas: &WorkspacePath,
        locale: &str,
    ) -> Vec<PluginNodeStatus>;

    pub(crate) fn binding(
        &self,
        scope: &plugins::PluginScope,
    ) -> Result<Arc<ActivationBinding>, plugins::PluginError>;

    pub(crate) fn resolve_node_lease(
        &self,
        scope: &plugins::PluginScope,
        node: &plugins::NodeLease,
        purpose: NodeLeasePurpose,
    ) -> Result<ResolvedNodeLease, plugins::PluginError>;

    async fn load_enabled(&self, handle: &AppHandle) -> Result<(), AppError>;
    async fn publish_loaded(
        &self,
        handle: &AppHandle,
        loaded: LoadedPlugin,
        previous: Option<plugins::PluginHandle>,
    ) -> Result<InstalledPlugin, AppError>;
    fn publish_generation(&self, active: ActivePlugin) -> PluginGeneration;
    fn invalidate_generation(&self, plugin: &plugins::PluginId);
    async fn unload_generation(&self, handle: plugins::PluginHandle);

    async fn get_config(
        &self,
        binding: Arc<ActivationBinding>,
        cancel: CancellationToken,
    ) -> Result<plugins::ConfigDocument, plugins::PluginError>;
    async fn set_config(
        &self,
        binding: Arc<ActivationBinding>,
        expected_revision: &str,
        json: &str,
        cancel: CancellationToken,
    ) -> Result<plugins::ConfigDocument, plugins::PluginError>;
    async fn read_node_input(
        &self,
        handle: &AppHandle,
        binding: Arc<ActivationBinding>,
        lease: ResolvedNodeLease,
        cancel: CancellationToken,
    ) -> Result<plugins::NodeInput, plugins::PluginError>;
    async fn set_node_status(
        &self,
        handle: &AppHandle,
        binding: Arc<ActivationBinding>,
        lease: ResolvedNodeLease,
        label_key: &str,
        cancellable: bool,
    ) -> Result<(), plugins::PluginError>;
    async fn clear_node_status(
        &self,
        handle: &AppHandle,
        binding: Arc<ActivationBinding>,
        lease: ResolvedNodeLease,
    ) -> Result<(), plugins::PluginError>;

    async fn legacy_inventory(&self, handle: &AppHandle)
        -> Result<Vec<LegacyPluginEntry>, AppError>;
}
```

`NodeLeasePurpose` is `Action` or `Status`; `ResolvedNodeLease` carries the lease fields needed by host calls. `ActivationBinding.status` is `Pending`, `Published`, or `Revoked`; every host call checks it under the cloned `Arc`, so a revoked generation cannot re-register even if a guest call is in flight.

### 2.6 `adapters/plugin_host.rs`

```rust
pub(crate) struct AppPluginHost {
    shared: Weak<Shared>,
}

impl AppPluginHost {
    pub(crate) fn new(shared: Weak<Shared>) -> Self;
    fn handle(&self) -> Result<AppHandle, plugins::PluginError>;
    fn binding(
        &self,
        scope: &plugins::PluginScope,
    ) -> Result<Arc<ActivationBinding>, plugins::PluginError>;
}

impl plugins::HostServices for AppPluginHost {
    fn get_config(
        &self,
        scope: &plugins::PluginScope,
    ) -> plugins::PluginFuture<'_, Result<plugins::ConfigDocument, plugins::PluginError>>;

    fn set_config(
        &self,
        scope: &plugins::PluginScope,
        expected_revision: &str,
        json: &str,
    ) -> plugins::PluginFuture<'_, Result<plugins::ConfigDocument, plugins::PluginError>>;

    fn read_node_input(
        &self,
        scope: &plugins::PluginScope,
        node: &plugins::NodeLease,
    ) -> plugins::PluginFuture<'_, Result<plugins::NodeInput, plugins::PluginError>>;

    fn set_node_status(
        &self,
        scope: &plugins::PluginScope,
        node: &plugins::NodeLease,
        label_key: &str,
        cancellable: bool,
    ) -> plugins::PluginFuture<'_, Result<(), plugins::PluginError>>;

    fn clear_node_status(
        &self,
        scope: &plugins::PluginScope,
        node: &plugins::NodeLease,
    ) -> plugins::PluginFuture<'_, Result<(), plugins::PluginError>>;
}
```

`AppPluginHost` never holds `AppHandle` strongly; it upgrades `Weak<Shared>` per call to avoid a `Shared → PluginCoordinator → PluginHost → HostServices → AppHandle → Shared` cycle. It runs on the plugin host worker/runtime, so it calls internal async functions directly and does not use `AppHandle::on_runtime` (which would double-spawn). HTTP host calls are not implemented in A3; return `plugins.capability_unavailable` until the strict request-context seam replaces `crates/app/src/adapters/plugin_http.rs:9-38`.

### 2.7 `AppEvent` variants (`contracts.rs:759-835`)

Insert before the closing brace:

```rust
PluginsChanged {
    generation: PluginGeneration,
},
PluginSettingsChanged {
    plugin: plugins::PluginId,
    generation: PluginGeneration,
    revision: u64,
},
PluginNodeStatusChanged {
    project: ProjectEpoch,
    canvas: WorkspacePath,
    node: SymbolId,
    plugin: plugins::PluginId,
    generation: PluginGeneration,
    lease: PluginNodeLease,
    present: bool,
},
```

- `PluginsChanged` is global inventory scope; `generation` is the new global inventory generation. Emitted after each successful publish/disable/revoke/uninstall/fault and after permanent delete.
- `PluginSettingsChanged` is plugin-generation scope; `revision` is the host-assigned page revision. Emitted after a settings event produces a new tree.
- `PluginNodeStatusChanged` is project/canvas/node/generation/lease scope; `present` tells UI to add or remove. UI re-queries `plugin_node_statuses(canvas, locale)` for labels, so no localized text is carried in events.
- `AppSnapshot` is unchanged; plugin inventory is fetched on demand. This keeps the 256-slot broadcast channel and every snapshot small.
- All three variants are emitted with `Shared.state` locked only for `State::emit` (`runtime.rs:82-89`), after the coordinator lock is released.

## 3. Capability tokens and semantic scope

### 3.1 Binding

A node action is invoked only after the app has both scope objects:

- `AppHandle::capture_semantic_scope` (`crates/app/src/semantic_run.rs:958-971`) captures `ProjectEpoch`, runtime id (epoch session), `Workspace`, `SemanticReadToken { snapshot_version, watch_generation }`, and `Arc<SemanticSnapshot>`. `SemanticReadToken` is at `semantic_run.rs:177-198`; `SemanticRunScope` accessors at `semantic_run.rs:227-245` are crate-visible.
- `AppHandle::open_semantic_canvas` (`crates/app/src/semantic_canvas.rs:753-774`) returns `SemanticCanvasView { path, document, revision, snapshot_version }` (`semantic_canvas.rs:22-51`).

`invoke_plugin_node_action` runs this sequence in its task:

1. `state.available()` (`runtime.rs:96-101`).
2. `let before = handle.project_epoch()?`; `let scope = handle.capture_semantic_scope()?`; require `scope.epoch() == &before`.
3. Find `row = scope.snapshot().core().row(node.as_str())`; require `SymbolCategory::GenerationNode`, take `row.media_type()` and `row.revision()`.
4. `let view = handle.open_semantic_canvas(&request.canvas).await?`; require `view.revision() == &request.canvas_revision`; require `view.snapshot_version() == scope.read_token().snapshot_version()`.
5. Re-read the current epoch; require it still equals `before` and `scope.epoch()`; otherwise `plugins.stale_handle`. This closes the `open_semantic_canvas` read-after-lock race described in section 6 item 10.
6. Create `PluginNodeLease` from 32 random bytes (uuid-derived, hex), insert `NodeLeaseEntry` with all fields above, and use the token as the WIT `node-lease`.
7. Build `plugins::ActionInput { node: plugins::NodeLease::new(token), media_type }` and call `handle.invoke_node_action(action, input, cancel)`.

### 3.2 Host-call validation

Every `AppPluginHost` call performs, in order:

1. `State::available()`; failure → `plugins.cancelled`/`plugins.stale_handle`.
2. `binding(scope)`: look up `(scope.plugin_id(), scope.package_digest())` in `PluginState.bindings`; require `ActivationBinding.status != Revoked`; if `scope.instance()` is present, require it matches the binding's instance. Missing/revoked → `plugins.stale_handle`.
3. Purpose check: `get_config` allows `Activation`, settings, node action, provider; `set_config` rejects `Activation`; node input/status require `NodeAction`.
4. For node calls, `resolve_node_lease`:
   - token exists, not expired, not cancelled;
   - `entry.plugin == scope.plugin_id()`, `entry.generation == binding.generation`;
   - current `scope = capture_semantic_scope()`; `scope.epoch() == entry.project`; `scope.read_token() == entry.read`;
   - `scope.snapshot().core().row(entry.node.as_str())` exists, `row.revision() == entry.node_revision`, `row.media_type() == entry.media_type`;
   - for `set_node_status`/`clear_node_status`: `open_semantic_canvas(entry.canvas)` returns `revision == entry.canvas_revision` and `snapshot_version == entry.canvas_snapshot_version`;
   - failure → `plugins.stale_handle`.
5. Permission check: live manifest declaration ∩ `binding.grants` ∩ call purpose. `read_node_input` and action visibility require `grants.allows_node_read(media)`; `set_node_status` requires `grants.allows_node_status(media)`. Failure → `plugins.permission_denied`.

`read_node_input` then calls `prepare_semantic_generation(&scope, node, cancel)` (`platform_entry.rs:1619-…`) and `compiled_prompt(plan)` (`semantic_run.rs:145-175`), returning `NodeInput { prompt, references: Vec::new() }`. Caller references are empty in Sprint A; Sprint B/C adds media handles bound to the same lease.

`set_node_status` validates `label_key` exists in the package dictionary (install already required every static `en` key), stores `NodeStatusEntry { label_key, cancellable }` under the lease, and emits `PluginNodeStatusChanged { present: true }` after dropping the coordinator lock. One status per lease; a second set replaces it. Total statuses are capped at 256 per project; the oldest is evicted with a `present: false` event.

`clear_node_status` removes only the calling lease's status and emits `present: false`.

### 3.3 Cancellation and revocation

- `cancel_plugin_node_action` and `cancel_plugin_node_status` call `revoke_lease(lease, RevokeReason::User)` synchronously. `revoke_lease` removes the entry (and its status), cancels `entry.cancel`, then schedules `HostEvent::NodeCancelled(node-lease)` on the runtime with a 500 ms timeout. The guest cannot win a race to register new capabilities because registration requires resolving the already-removed lease.
- Action completion and failure both call the same removal path before returning the `TaskHandle` result; a guest `set-status` racing completion gets `plugins.stale_handle`.
- `PluginCoordinator::invalidate_generation(plugin)` removes every lease/status whose `plugin` matches, marks the generation's `ActivationBinding` `Revoked`, cancels tokens, and only then unloads the old handle. Existing in-flight calls fail at their next host import.
- `invalidate_project(project_id)` removes every lease/status with that `project_id` and cancels tokens; it does not change plugin generations. `on_project_closed` then sends `node-cancelled` events for the removed action leases. Project switch creates a new runtime id, so a lease from project A can never match project B even if the old project is reopened.
- Generation replacement (upgrade, disable, revoke, uninstall) also clears all statuses for that plugin, so `PluginNodeStatusChanged` `present: false` events are emitted for each removed status before `PluginsChanged`.

## 4. Install, upgrade, uninstall, and permanent delete

### 4.1 Inspect

1. UI selects a file through `Dialogs::select_file` (`contracts.rs:438-446`) and calls `inspect_plugin_package(path, locale, cancel)`.
2. App opens the path with `symlink_metadata`, requires a regular file (no symlink), rejects size > 20 MiB, then reads through `take(20 MiB + 1)` and rejects overflow. This is the only read of the source path.
3. SHA-256 is computed; `PluginHost::inspect(&bytes)` returns `VerifiedPackage`; require digest, schema version, world, WIT version, manifest ID/version, and contribution IDs to be internally consistent (A1 owns the checks).
4. Read `storage.retained_data(id)`; `retained_config` is true when a config file exists for the ID (any digest).
5. Create the ticket token and pending entry; return `PluginInspection`.

### 4.2 Confirm and install

1. Consume the ticket atomically; expired/consumed → `plugins.stale_handle`.
2. `approve_permissions == false` → `plugins.permission_denied`; do not read the registry.
3. Read and parse `registry.json` under `registry_lock`. Locate the same ID.
   - No entry: install.
   - Candidate precedence > active: upgrade.
   - Candidate precedence == active and digest == active: repair/reinstall; keep `enabled`; update grants and install time after success.
   - Candidate precedence == active and digest != active: `plugins.not_newer` (build-metadata-only changes are not upgrades).
   - Candidate precedence < active: `plugins.not_newer`.
4. Build the candidate config:
   - New install, no retained config: defaults from `[config.fields]`; a required field without a default makes the package invalid (`plugins.invalid_package`).
   - Reinstall/re-enable with retained config and `rebind_retained_config == true`: read the retained config, validate it against the current declarations; use it, `config_bound = true`.
   - Retained config and rebind false: defaults, `config_bound = false`; the retained file stays untouched. On the first successful `set-config`, the coordinator overwrites the retained file (holding the per-plugin config lock) and persists `config_bound = true`.
   - Upgrade: start from the previous bound config object; keep values whose declared type matches; drop fields declared by the old manifest but absent from the new manifest; fill missing fields from candidate defaults; fail `plugins.invalid_package` if a required candidate field has no compatible value or default; preserve unknown keys that neither manifest declares.
5. Register a `Pending` `ActivationBinding` with candidate grants/config/manifest in `PluginState.bindings`; call `PluginHost::load(verified.clone(), grants)`. Activation may read config and describe contributions; `set-config` is rejected during `Activation`. If activation fails (`trap`, timeout, incompatible imports), remove the pending binding, run a bounded `deactivate` best effort, and return the mapped `PluginError`. No durable write has happened.
6. Durable writes, in this order:
   - Ensure the package/config directories.
   - `storage.create_package(id, digest, bytes)`; identical existing bytes is success.
   - If `config_bound`, `storage.write_config(id, digest, expected, json)` where `expected` is `None` for a new file, the current revision for a retained/upgrade file, or the current revision for the unbound-first-write case.
   - `storage.write_registry(new_bytes, current_revision)` with the entry `{id, active_digest, version, enabled, approved_permissions, installed_at_ms, config_bound}`. `current_revision` is `None` for the first registry write and the previous revision otherwise.
7. If any step in 6 fails: best-effort delete only package/config files created by this attempt and not referenced by the still-unchanged registry; run `deactivate` on the candidate; keep the old generation, grants, config pointer, and leases untouched. Return `app.conflict` for registry CAS, `plugins.config_conflict` for config CAS, or the storage error.
8. On success: if an old generation exists, `invalidate_generation(old)` (revokes leases/statuses and marks old binding `Revoked`), then `PluginHost::unload(old)` with a 500 ms budget. Assign a new `PluginGeneration` via `next_generation.fetch_add(1)`, move the pending binding to `Published`, insert `ActivePlugin`, update `PluginState.generation`, and emit `PluginsChanged { generation }`.
9. Return `InstalledPlugin`.

Upgrade rollback guarantee: because candidate activation is isolated in a pending binding and the registry CAS is the last durable write, any failure before step 8 leaves the old active pointer, grants, config file, generation, and leases untouched. This is stricter than "restore previous grants, config pointer, and runtime state" because no restore write is needed. The proposal's literal "deactivate the old generation before commit" is intentionally relaxed only for the activation window: the old generation remains the only addressable generation until the registry commit; the candidate is reachable only through its pending scope, and activation has no external side effects.

### 4.3 Enable, disable, revoke

- Enable (`set_plugin_enabled(true)`): read the registry, require non-empty grants, re-read and re-inspect the stored package, build config from `config_bound`, register a pending binding, call `PluginHost::load`. Only after success, CAS `enabled = true`; then publish the generation, emit, and return. A load failure leaves `enabled = false` and returns the fault; the registry is not rewritten.
- Disable (`set_plugin_enabled(false)`): CAS `enabled = false` first (grants preserved), then `invalidate_generation`, `PluginHost::unload`, remove the active entry, emit. If the CAS fails, nothing changes. The plugin can be re-enabled with the stored grants without re-confirmation.
- Revoke (`revoke_plugin_grants`): CAS `enabled = false` and `approved_permissions = empty` first, then invalidate/unload, emit. Re-enabling now returns `plugins.permission_denied`; a new inspect/confirm cycle is required to re-approve.
- A `Failed`/`Faulted` active plugin remains in the registry as enabled; `InstalledPlugin.status = Faulted`. Restart retries it; disabling stops retries.

### 4.4 Uninstall and permanent delete

Uninstall (registration and grants only):

1. Under `registry_lock`, read the registry; require `expected` generation; missing ID → `app.not_found`.
2. CAS the registry with the entry removed. This is the durable pointer; a crash after this point means the plugin is not loaded on restart.
3. `invalidate_generation`, `PluginHost::unload`, remove the active entry, emit `PluginsChanged`.
4. Keep `plugins/packages/<segment>/<digest>.ofplugin` and `plugins/config/<segment>/<digest>.json`; return `PluginUninstallReport` with both retained flags true. Credentials are retained (Sprint A creates none).

Permanent delete (separate explicit confirmation):

1. `plugin_deletion_target(id)` requires the ID to be absent from the registry, reads `retained_data`, and returns exact package digests and the config revision string.
2. UI shows what will be deleted and only then calls `target.confirmed_by_user()`.
3. `delete_plugin_data(approval)` takes `registry_lock` to exclude concurrent installs of the same ID, re-reads `retained_data`, and compares the exact package set and config revision; a change → `plugins.stale_handle`, nothing deleted.
4. Deletes each package and config through `workspace.prepare_deletion(...).confirmed_by_user() + remove(...)`; deletes host-known credential references for that plugin (none in Sprint A); emits `PluginsChanged { generation }`.
5. Deletion is idempotent for already-missing files; a mid-way failure returns the error and leaves the rest intact. Never deletes global settings, project data, browser profiles, or published project assets.

### 4.5 Settings pages

- `plugin_settings_view(query, cancel)`: require active binding, generation match, `settings_page == true`, and no other interaction in flight. If the cached tree's locale and revision match, return it; otherwise call `PluginHandle::render_settings(locale, revision, cancel)`, validate/cap at the kernel (256 KiB, depth 16, 512 nodes, 4 KiB strings), cache `Arc<UiTree>` and the next host revision, and return. Errors keep the last valid tree and return `AppError`; the UI keeps rendering the old tree.
- `plugin_settings_event(event, cancel)`: require the event revision equals the cached revision and no call is in flight; build `{revision,id,kind,value}` JSON with the host-assigned revision; call `PluginHandle::settings_event`; on a new tree, increment the revision, cache, emit `PluginSettingsChanged { plugin, generation, revision }`, and return. Repeated or concurrent interactions → `plugins.stale_handle`; the guest is not called.
- Guest `set-config` during a settings event goes through `AppPluginHost::set_config`, which takes the per-plugin config mutex, checks `expected_revision == state.revision` (`plugins.config_conflict` otherwise), validates against declarations, merges unknown keys, writes storage, and returns the new `ConfigDocument`.

## 5. Owned files and acceptance tests

### 5.1 Owned app-side files

| File | Change |
|---|---|
| `crates/app/Cargo.toml` | Add `plugins.workspace = true` (or `plugins = { path = "../plugins" }` if the root workspace dependency is not added by A1/D1). No other dependency. |
| `crates/app/src/app.rs` | Add `mod plugins_runtime;`; `pub use contracts::*` already re-exports the new types. No change to `adapters` visibility. |
| `crates/app/src/runtime.rs` | Add `pub(crate) plugins: Arc<crate::plugins_runtime::PluginCoordinator>` to `Shared`. No `State` change. |
| `crates/app/src/startup.rs` | Open `PluginDataStorage` after lock-directory resolution and before settings; construct the coordinator in `Shared`; call `plugins.start` after project restore; restructure `shutdown` so plugin teardown always runs; set a temp lock directory in the `test_app` unit helper. |
| `crates/app/src/contracts.rs` | Add the section 2.1 types, the `AppEvent` variants, and `pub use plugins::{PackageDigest, PluginId}`. |
| `crates/app/src/plugins_runtime.rs` | New: coordinator, registry parsing/CAS, activation bindings, config merge, lease table, node action/status, legacy inventory, `AppHandle` methods, unit tests for config merge and registry preservation. |
| `crates/app/src/adapters.rs` | Add `pub(crate) mod plugin_host;` next to `plugin_http` at line 25. |
| `crates/app/src/adapters/plugin_host.rs` | New: `AppPluginHost` (`HostServices`) and `DataPluginStorage` (`PluginStorage`). |
| `crates/app/src/project.rs` | Add `plugins.invalidate_project(previous_id)` and `plugins.on_project_closed(previous_id).await` in `switch_project` (lines 87-91); add `plugins.on_project_closed(closed_project_id).await` in `close_inner` (lines 290-293). |
| `crates/app/tests/plugins.rs` | New install/lifecycle/settings/legacy integration tests. |
| `crates/app/tests/plugin_scope.rs` | New node-action/status/project-switch integration tests. |

No changes to `crates/plugins`, `crates/ui`, `crates/workspace`, `semantic_run.rs`, or `semantic_canvas.rs`. `crates/app/src/adapters/plugin_http.rs` is untouched in A3; its fixed timeout/fresh token remain a Sprint B dependency (section 6 item 18).

### 5.2 Acceptance tests

`crates/app/tests/plugins.rs`:

1. `post_confirmation_package_replacement_installs_the_confirmed_snapshot` — inspect package A, overwrite the source path with valid package B, confirm A's ticket; assert installed digest and stored bytes are A, the second use of A's ticket returns `plugins.stale_handle`, and installing B requires a fresh ticket (or returns `plugins.not_newer` when precedence is not greater).
2. `failed_upgrade_activation_preserves_previous_generation_config_and_leases` — install v1, capture registry bytes/config/generation, confirm v2 whose `activate` traps; assert `plugins.trap`, unchanged registry bytes, no v2 package file, unchanged v1 generation, and a v1 node action still works.
3. `plugin_operations_leave_global_settings_and_unknown_fields_untouched` — seed `settings.json` with `nodeConfigs`, `toolConfigs`, `extConfigs`, `pluginInstalledAt`, `disabledSkills`, `settings.general.nodeMenu`, and a future root key; run install/enable/disable/revoke/uninstall/delete; assert the file bytes and revision are unchanged. This complements the existing `crates/workspace/tests/settings.rs::legacy_settings_round_trip_preserves_unknown_fields` (line 216) and `written_settings_round_trip_preserves_unknown_fields_and_key_order` (line 260).
4. `plugin_config_merge_preserves_unknown_keys_and_rejects_undeclared_fields` — unit test in `plugins_runtime.rs` or integration test: existing `{compact: true, future: "x"}`, incoming `{compact: false}` yields `{compact: false, future: "x"}`; incoming `{nope: 1}` returns `plugins.invalid_package`; the stored file is untouched on rejection.
5. `legacy_plugin_inventory_is_read_only_and_honors_disabled_markers` — fixture data root with `nodes/alpha.umd.js`, `nodes/alpha.disabled`, `nodes/beta.umd.js`, `tools/t.tool.js`, `ext/x.ext.js`, `ext/ext-y.umd.js`, a symlink, and a directory; assert names/types, `alpha` disabled, `beta` enabled, `pluginInstalledAt` keys override mtime, symlink/directory skipped, and every source file's bytes and metadata are unchanged (including an unreadable file, proving no content read).
6. `install_grants_and_package_bytes_persist_in_temporary_data_directory` — install with the canonical grants; assert `plugins/registry.json` has schema 1, active digest/version/enabled/approved permissions/installed_at_ms, `plugins/packages/<seg>/<digest>.ofplugin` matches the input bytes and SHA-256, config file is absent until first write, `MemoryCredentials` is empty, and a restart of the app on the same data directory lists the plugin enabled with the same grants.
7. `revoked_plugin_requires_reinstall_confirmation_before_enable` — revoke; assert grants empty and enable returns `plugins.permission_denied`; reinstall same package with a new ticket restores grants.
8. `uninstall_retains_data_and_permanent_delete_requires_stale_checked_approval` — uninstall; assert package/config remain and reinstall reports `retained_config == true`; create deletion target, confirm, delete; assert files gone, restart lists nothing; a second delete is idempotent.
9. `settings_page_rejects_stale_revisions_and_keeps_last_tree` — render fixture page revision 1; event with revision 0 returns `plugins.stale_handle`; event with revision 1 returns revision 2 and emits `PluginSettingsChanged`; concurrent second event returns `plugins.stale_handle`.

`crates/app/tests/plugin_scope.rs`:

10. `project_switch_revokes_active_node_action_leases_and_clears_status` — open project A, install the node-action fixture, invoke an action that calls `set-status` and then waits; switch to project B; assert the task ends with `plugins.cancelled`/`plugins.stale_handle`, `plugin_node_statuses(A_canvas)` is empty, the old lease is rejected, and switching back to A does not revalidate it.
11. `project_close_revokes_node_leases_without_events_after_shutdown` — close project and then shut down; assert no lease survives, no panic from event emission after `state.events = None`, and a new app start on the same data directory succeeds (the plugin lease was released).
12. `node_action_menu_requires_active_generation_node_read_grant_and_node_type` — install a settings-only package and a node-action package; assert no action without `node_read`, no action for a non-generation node or mismatched media type, and a stale `PluginGeneration` invocation returns `plugins.stale_handle`.

Fixtures for a generation node and semantic canvas should reuse the existing `common::create_semantic_project` helper (`crates/app/tests/common/mod.rs`) and the semantic generation fixtures already used by `crates/app/tests/semantic_generation*.rs`; do not add new synthetic project formats.

### 5.3 Targeted commands

```
cargo check -p app
cargo test -p app --test plugins --test plugin_scope
cargo test -p app plugins_runtime
cargo test -p app --test project_lifecycle
cargo test -p workspace --test settings --test operations
cargo fmt --check
cargo clippy -p app --all-targets --all-features -- --deny warnings
```

`cargo test -p workspace --test settings --test operations` is the proposal's A3 gate and covers the settings round-trip and atomic-write contracts this design relies on. The app tests are the new gate for install/upgrade/scope behavior.

## 6. Current code versus the proposal, and resolutions

1. **Startup order differs.** Proposal: data-directory lease → global settings → restore project → load/publish plugins during business port assembly (`01-plugin-kernel.md:360`). Current: no data lease; settings → media ports → `Shared` → project restore (`startup.rs:40-151`). Resolution: acquire the plugin data lease at `startup.rs` after line 46, before settings; create the coordinator in `Shared`; publish after project restore and before `application started`. `install_semantic_media_ports` stays pre-`Shared` because it has no plugin dependency.

2. **"During business port assembly" cannot mean `PlatformPorts`.** `PlatformPorts` is immutable after `Shared` construction (`contracts.rs:470-481`, `startup.rs:78-117`) and has no slot for a coordinator. Resolution: `plugins` is a direct `Shared` field; `HostServices`/`PluginStorage` are the plugin module's ports implemented by app adapters (`docs/architecture/modules/app.md:91`), not platform ports. Media-provider publication is Sprint B, not A3.

3. **Shutdown is not reverse and can skip teardown.** `App::shutdown` returns early if `close(true)` fails (`startup.rs:165`) and closes the project before agent/media stop. Resolution: capture `close_result`, always run `plugins.on_shutdown`, agent, media, connectors, then propagate `close_result`; revoke plugin grants synchronously inside `close_inner` so no capability outlives the project. Plugin teardown runs after project close but before agent/media; the data lease is released before log flush.

4. **No data-directory lease exists.** `ProjectEditLease` is only used for projects (`project.rs:39`, `runtime.rs:70`) and automation uses a `scheduler` namespace (`adapters/automation_store.rs:29-34,113-119`). Resolution: `DataPluginStorage::open` opens `WorkspaceRoot::open_or_create(data_directory)` and calls `try_lock_editing` on `lock_directory.parent().join("plugins")`; `ProjectInUse` makes the plugin API unavailable with `plugins.capability_unavailable`, while the rest of the app starts.

5. **Install path substitution is possible in the reviewed design.** The review (`00-review.md:19`) flags passing a path separately to inspect and install. Resolution: the ticket stores the read bytes and digest; confirm never reopens the source path. App computes SHA-256 with the existing `crate::adapters::attachment_store::sha256_hex` (`adapters/attachment_store.rs:400`) so no new dependency or digest implementation is introduced.

6. **`FileRevision` is not string-parseable.** `workspace::FileRevision` is opaque (`workspace/src/files.rs:44-67`) and `PluginStorage` crosses a crate boundary with only strings. Resolution: storage returns revision strings for display/CAS comparisons but re-reads the file on every conditional write and uses the current `FileRevision` + `WorkspaceEntryKey` in `write_checked`; no `FileRevision::parse` is added. This is the `automation_store.rs:63-97` pattern.

7. **Valid plugin IDs can be invalid path segments.** `WorkspacePath::parse` rejects Windows reserved device names including dotted bases (`workspace/src/path.rs:17-48`), so an ID such as `con.plugin` cannot be used verbatim under `plugins/packages/<id>`. Resolution: `<segment>` is the raw ID only when `WorkspacePath::parse` accepts the full path; otherwise it is `~` + lowercase hex of the ID bytes (≤193 chars for a 96-byte ID). The registry stores the canonical ID, so lookup is deterministic and collision-free.

8. **Workspace writes do not create parents.** A plain `write` requires the parent directory to exist (`workspace/src/files.rs:882-902`). Resolution: `DataPluginStorage` creates `plugins`, `plugins/packages/<segment>`, and `plugins/config/<segment>` with `Workspace::create_directory` (`workspace/src/operations.rs:97-129`), treating `AlreadyExists` as success.

9. **`SemanticRunScope` accessors are crate-private and `SemanticCanvasView` has no project identity.** `semantic_run.rs:227-245` is `pub(crate)`, and `SemanticCanvasView` (`semantic_canvas.rs:22-51`) carries only path/document/revision/snapshot version. Resolution: leases live in app and combine `capture_semantic_scope` with `open_semantic_canvas`; `ProjectEpoch` is stored separately in the lease. No semantic module change is needed.

10. **`open_semantic_canvas` has a read-after-lock race.** It captures the workspace/semantic under the state lock, then reads the file and builds the view (`semantic_canvas.rs:759-771`); a project switch can occur during the read. Resolution: `invoke_plugin_node_action` captures `ProjectEpoch` before and after the canvas read and rejects any change with `plugins.stale_handle`; `set_node_status` re-opens the canvas and compares both revision and snapshot version. This is stricter than the A3 requirement and closes the window.

11. **Plugin events use `ProjectEpoch`, existing events use `ProjectId`.** `AppEvent::SemanticSnapshotChanged` etc. carry `ProjectId` (`contracts.rs:801-834`), which survives reopening the same project. Resolution: plugin capability events use `ProjectEpoch` because leases must invalidate on any project session change; this is the scoping the proposal asks for. D4 must add explicit arms instead of relying on the `_ => false` wildcard at `ui/src/state/app_state.rs:260`.

12. **`AppSnapshot` has no plugin inventory.** Adding it would enlarge every snapshot and every broadcast (`runtime.rs:141-168`). Resolution: keep `AppSnapshot` unchanged; UI subscribes, then calls `plugin_inventory`, and refreshes on `PluginsChanged`. Events are advisory; inventory is re-fetchable current state, matching the app's resync model.

13. **`PluginHost`/`PluginScope` shape is not final.** The module document's `load(&self, package: Vec<u8>, grants)` (`docs/architecture/modules/plugins.md:104`) is a sketch; A2 may return async handles or name fields differently. Resolution: app depends only on the names in section 0; if `PluginScope` lacks `instance()`, bindings key on `(plugin_id, package_digest)`; if `load` does not run `activate`, call `PluginHandle::activate` immediately after; if `unload` takes an ID, use the handle's manifest ID. The pending `ActivationBinding` is registered before `load`, so `get-config` works during activation regardless.

14. **Upgrade deactivation order differs.** Proposal: deactivate old, commit new pointer only after candidate activation, restore old on failure (`01-plugin-kernel.md:10`). Resolution: keep the old generation addressable while the candidate activates in a pending binding; commit the registry pointer last; then revoke/unload the old. Failure before the commit needs no restore write, leaves old grants/config/leases intact, and still guarantees "new generation only after durable persistence" and "candidate activation before commit". The only relaxation is a brief two-store window during activation, which is safe because activation has no external side effects and the candidate is not published.

15. **Registry schema needs `config_bound`.** The proposal's registry fields (`01-plugin-kernel.md:15`) omit anything that records whether retained config was rebound. Without it, a reinstall that declined rebind would silently bind the retained file after an app restart. Resolution: add `config_bound: bool` to each schema-1 entry. This is a new schema with no released registry files; if a registry written by an earlier A3 build lacks the field, `serde(default = true)` preserves the previous behavior.

16. **Unknown keys versus "reject unknown keys on write".** Proposal rejects unknown config keys and type mismatches (`01-plugin-kernel.md:9`) but also requires unknown settings round-trips. Resolution: storage preserves stored JSON byte-for-byte on read; the coordinator merges a validated `set-config` object over existing unknown keys and rejects any incoming key not declared by the manifest, as well as type mismatches and size overflows. Removed declared fields are removed; unknown fields survive upgrades/downgrades. Global settings are never touched by plugin operations.

17. **Stable error codes have no invalid-config or registry-CAS code.** The list at `01-plugin-kernel.md:333` includes `plugins.config_conflict`, `plugins.stale_handle`, and `plugins.invalid_package`, but not invalid config or registry conflict. Resolution: use `plugins.invalid_package` for manifest/config schema or type violations, `plugins.config_conflict` for config revision CAS, `plugins.stale_handle` for ticket/generation/lease/registry staleness, and the existing `app.conflict` for registry CAS where the UI treats it like a settings conflict. Do not invent new codes without A1.

18. **`plugin_http_request` violates the strict egress contract.** It uses a fixed 30 s timeout, a fresh cancellation token, and caller-supplied hosts (`adapters/plugin_http.rs:9-38`), while lifecycle item 6 requires host-constructed context, shared deadline/cancellation, strict origin/DNS/connected-address checks, and no proxy bypass. Resolution: A3 does not expose HTTP through `HostServices`; `host-http` calls return `plugins.capability_unavailable` until the strict context API is added. Do not wire the current `plugin_http_request` into the coordinator.

19. **Credential keys cannot represent plugins.** `CredentialKey` supports only `text-provider` and `media-provider` (`contracts.rs:311-354`). Resolution: add `CredentialKey::plugin(id, purpose, instance)` and its `parse_reference` arm now (format `plugin:<id>:<purpose>:<instance>`), but Sprint A writes no plugin credentials; uninstall retains them, permanent delete removes only host-known references, and Sprint B's provider adapter uses the new constructor. `SystemCredentialStore` (`credentials.rs`) is unchanged.

20. **Media provider publication is test-only.** `MediaCoordinator::install_plugin` is `#[cfg(feature = "test-support")]` (`media_generation.rs:103-104`), and `semantic_media_registry` reads the single `PlatformPorts` provider (`media_generation.rs:2164-2186`). Resolution: A3 loads plugin handles and indexes settings/node-action contributions only; B2 owns runtime provider registration and per-instance stores. Do not change `assemble_media_registry` in A3.

21. **Legacy inventory cannot live in `plugins`.** `plugins` may depend only on `types`, `logging`, and foundational libraries (`docs/architecture/modules/plugins.md:44-55`), while the inventory needs a read-only data-root `Workspace`. Resolution: inventory lives in `plugins_runtime.rs` and uses `Workspace::list`/`stat` read-only. Master rules verified: `nodes/*.umd.js` with `<name>.disabled` (`master:apps/server/src/utils/plugins/nodes.ts`, `listNodeServerTools`/`readNode`), `tools/*.tool.js` with `<name>.disabled` (`master:.../tools.ts`, `listTools`), and `ext/*.ext.js` / `ext/ext-*.umd.js` with `<name>.disabled` (`master:.../ext.ts`, `extNameFromFile`; `master:apps/server/src/routes/ext/list.ts`). Install time comes from `pluginInstalledAt` keys `node:<name>`, `tool:<name>`, `ext:<name>`, falling back to file mtime. Nothing is read from source files, and no marker or file is created or renamed.

22. **`startup.rs::test_app` would take the real user lock.** It calls `AppConfig::new` without `with_lock_directory` (`startup.rs:298-310`), while `tests/common/mod.rs:101-108` correctly uses a temp lock directory. Resolution: set `temp.path().join("locks")` in `startup.rs::test_app` in the same A3 change; every plugin test uses `common::start_app*` or the same explicit lock directory. Otherwise the new data lease would make unit tests depend on the real `$XDG_STATE_HOME`.

23. **UI stubs disagree with the feature.** `crates/ui/src/plugin_ui.rs::validate_and_render_ui_tree` returns an empty element and `settings/shell_and_general.rs:2106-2114::render_plugins` shows an unavailable notice. Resolution: A3 supplies typed `UiTree`/`UiEvent`, inventory, settings views, node actions, and statuses; A4 replaces the stubs and adds explicit `AppEvent` arms. A3 does not edit `ui`.

24. **Project close drops events before plugin teardown.** `close_inner` sets `state.events = None` on shutdown (`project.rs:281-283`). Resolution: `PluginCoordinator::on_shutdown` performs state mutation and handle unloading only; it never emits `AppEvent`. Status removal during project close happens before `events = None` or is emitted best-effort; delivery is not required for correctness because UI drops project-scoped state on `ProjectChanged(None)`.

## 7. Summary of the resulting behavior

- One `PluginCoordinator` lives in `Shared`, starts after project restore, holds the data-directory lease for its lifetime, and holds per-plugin `PluginHost` generations.
- Install/upgrade never read the source path after inspect; every generation is published only after the registry pointer is durably updated; upgrade failure leaves the old generation fully intact.
- Every node action and status is a host-revocable token bound to plugin generation, project epoch, semantic read token, canvas revision, node, and node revision. Project switch, project close, generation replacement, expiry, and user cancellation all revoke synchronously before the guest is notified.
- Plugin settings pages, node actions, statuses, inventory, and legacy inventory are exposed only through typed `AppHandle` methods and generation/project-scoped `AppEvent`s; `ui` never parses plugin JSON, never sees host paths, and never gets a secret.
- All plugin writes go through the data-directory `Workspace` with exclusive create or revision-checked atomic overwrite; all plugin reads are capped; unknown global settings are never rewritten.
