use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use tokio::task::JoinHandle;
use types::CancellationToken;
use wasmtime::component::{Component, HasSelf, Linker};
use wasmtime::{Engine, ResourceLimiter, Store, Trap, UpdateDeadline};

use crate::contracts::{
    BrowserPageState, CallContext, CallPurpose, CaptureLease, ConfigSnapshot, DownloadHandle,
    HostEvent, HostServices, InspectedPackage, Localization, MediaHandle, NodeActionInput,
    NodeBinding, NodeLease, PackageDigest, PermissionGrants, PluginError, PluginErrorCode,
    PluginGeneration, PluginHttpMethod, PluginHttpRequest, PluginHttpResponse, PluginId,
    PluginManifest, PluginMediaType, PluginState, PluginSummary, PluginWorld, TabLease,
};
use crate::package::{VerifiedPackage, inspect_package};
use crate::scope::PluginScope;
use crate::ui_schema::{UiEvent, UiEventKind, UiEventValue, UiSnapshot, UiTree};

const HOSTCALL_FUEL: usize = 262_144;
const MAX_COMPONENT_HANDLES: usize = 4_096;
const MAX_TABLE_ELEMENTS: usize = 10_000;
const FAULT_LIMIT: usize = 3;
const FAULT_WINDOW: Duration = Duration::from_secs(600);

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

mod browser_abi {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "browser-plugin",
        imports: { default: async | trappable },
        exports: { default: async },
    });
}

#[derive(Clone, Debug)]
pub struct HostConfig {
    runtime: tokio::runtime::Handle,
    max_call_fuel: u64,
    general_timeout: Duration,
    activation_timeout: Duration,
    deactivation_timeout: Duration,
    max_queued_calls: usize,
    max_inflight_calls: usize,
    max_live_stores: usize,
    max_memory_bytes: usize,
    max_wasm_stack_bytes: usize,
    epoch_tick: Duration,
}

impl HostConfig {
    pub fn new(runtime: tokio::runtime::Handle) -> Self {
        Self {
            runtime,
            max_call_fuel: 10_000_000,
            general_timeout: Duration::from_secs(10),
            activation_timeout: Duration::from_secs(5),
            deactivation_timeout: Duration::from_millis(500),
            max_queued_calls: 32,
            max_inflight_calls: 8,
            max_live_stores: 16,
            max_memory_bytes: 64 * 1024 * 1024,
            max_wasm_stack_bytes: 1024 * 1024,
            epoch_tick: Duration::from_millis(20),
        }
    }

    pub fn with_max_call_fuel(mut self, fuel: u64) -> Self {
        self.max_call_fuel = fuel;
        self
    }

    pub fn with_general_timeout(mut self, timeout: Duration) -> Self {
        self.general_timeout = timeout;
        self
    }

    pub fn with_activation_timeout(mut self, timeout: Duration) -> Self {
        self.activation_timeout = timeout;
        self
    }

    pub fn with_deactivation_timeout(mut self, timeout: Duration) -> Self {
        self.deactivation_timeout = timeout;
        self
    }

    pub fn with_max_queued_calls(mut self, calls: usize) -> Self {
        self.max_queued_calls = calls;
        self
    }

    pub fn with_max_inflight_calls(mut self, calls: usize) -> Self {
        self.max_inflight_calls = calls;
        self
    }

    pub fn with_max_live_stores(mut self, stores: usize) -> Self {
        self.max_live_stores = stores;
        self
    }

    pub fn with_max_memory_bytes(mut self, bytes: usize) -> Self {
        self.max_memory_bytes = bytes;
        self
    }

    pub fn with_max_wasm_stack_bytes(mut self, bytes: usize) -> Self {
        self.max_wasm_stack_bytes = bytes;
        self
    }

    pub fn with_epoch_tick(mut self, tick: Duration) -> Self {
        self.epoch_tick = tick;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LegacyMapping {
    format_id: String,
    remote_id_key: Option<String>,
    model_key: Option<String>,
    media_type_key: String,
}

impl LegacyMapping {
    pub fn new(format_id: impl Into<String>, media_type_key: impl Into<String>) -> Self {
        Self {
            format_id: format_id.into(),
            remote_id_key: None,
            model_key: None,
            media_type_key: media_type_key.into(),
        }
    }

    pub fn with_remote_id_key(mut self, key: impl Into<String>) -> Self {
        self.remote_id_key = Some(key.into());
        self
    }

    pub fn with_model_key(mut self, key: impl Into<String>) -> Self {
        self.model_key = Some(key.into());
        self
    }

    pub fn format_id(&self) -> &str {
        &self.format_id
    }

    pub fn remote_id_key(&self) -> Option<&str> {
        self.remote_id_key.as_deref()
    }

    pub fn model_key(&self) -> Option<&str> {
        self.model_key.as_deref()
    }

    pub fn media_type_key(&self) -> &str {
        &self.media_type_key
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderCatalog {
    descriptor_json: String,
    model_schemas_json: String,
    legacy_mappings: Vec<LegacyMapping>,
}

impl ProviderCatalog {
    pub fn new(
        descriptor_json: impl Into<String>,
        model_schemas_json: impl Into<String>,
        legacy_mappings: Vec<LegacyMapping>,
    ) -> Self {
        Self {
            descriptor_json: descriptor_json.into(),
            model_schemas_json: model_schemas_json.into(),
            legacy_mappings,
        }
    }

    pub fn descriptor_json(&self) -> &str {
        &self.descriptor_json
    }

    pub fn model_schemas_json(&self) -> &str {
        &self.model_schemas_json
    }

    pub fn legacy_mappings(&self) -> &[LegacyMapping] {
        &self.legacy_mappings
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderBinding {
    provider_id: String,
    settings_json: String,
}

impl ProviderBinding {
    pub fn new(provider_id: impl Into<String>, settings_json: impl Into<String>) -> Self {
        Self {
            provider_id: provider_id.into(),
            settings_json: settings_json.into(),
        }
    }

    pub fn provider_id(&self) -> &str {
        &self.provider_id
    }

    pub fn settings_json(&self) -> &str {
        &self.settings_json
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderReference {
    role: String,
    media: MediaHandle,
    media_type: PluginMediaType,
}

impl ProviderReference {
    pub fn new(role: impl Into<String>, media: MediaHandle, media_type: PluginMediaType) -> Self {
        Self {
            role: role.into(),
            media,
            media_type,
        }
    }

    pub fn role(&self) -> &str {
        &self.role
    }

    pub fn media(&self) -> &MediaHandle {
        &self.media
    }

    pub fn media_type(&self) -> PluginMediaType {
        self.media_type
    }
}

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

impl ProviderGenerateRequest {
    pub fn new(
        model_id: impl Into<String>,
        media_type: PluginMediaType,
        prompt: impl Into<String>,
        mode: impl Into<String>,
        parameters_json: impl Into<String>,
    ) -> Self {
        Self {
            model_id: model_id.into(),
            media_type,
            prompt: prompt.into(),
            negative_prompt: None,
            mode: mode.into(),
            parameters_json: parameters_json.into(),
            references: Vec::new(),
            reference_order: Vec::new(),
        }
    }

    pub fn with_negative_prompt(mut self, prompt: impl Into<String>) -> Self {
        self.negative_prompt = Some(prompt.into());
        self
    }

    pub fn with_references(mut self, references: Vec<ProviderReference>) -> Self {
        self.references = references;
        self
    }

    pub fn with_reference_order(mut self, order: Vec<u32>) -> Self {
        self.reference_order = order;
        self
    }

    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    pub fn media_type(&self) -> PluginMediaType {
        self.media_type
    }

    pub fn prompt(&self) -> &str {
        &self.prompt
    }

    pub fn negative_prompt(&self) -> Option<&str> {
        self.negative_prompt.as_deref()
    }

    pub fn mode(&self) -> &str {
        &self.mode
    }

    pub fn parameters_json(&self) -> &str {
        &self.parameters_json
    }

    pub fn references(&self) -> &[ProviderReference] {
        &self.references
    }

    pub fn reference_order(&self) -> &[u32] {
        &self.reference_order
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderTaskData {
    remote_id: Option<String>,
    extra_json: String,
}

impl ProviderTaskData {
    pub fn new(remote_id: Option<String>, extra_json: impl Into<String>) -> Self {
        Self {
            remote_id,
            extra_json: extra_json.into(),
        }
    }

    pub fn remote_id(&self) -> Option<&str> {
        self.remote_id.as_deref()
    }

    pub fn extra_json(&self) -> &str {
        &self.extra_json
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProviderArtifact {
    Remote {
        url: String,
        expires_at_unix_ms: Option<u64>,
    },
    Inline {
        media_type: PluginMediaType,
        bytes: Vec<u8>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProviderSubmission {
    Pending(ProviderTaskData),
    Completed(Vec<ProviderArtifact>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProviderPoll {
    Waiting(Option<f32>),
    Completed(Vec<ProviderArtifact>),
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderCancelOutcome {
    Cancelled,
    AlreadyFinished,
    Unsupported,
    Unconfirmed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderPriceRequest {
    model_id: String,
    media_type: Option<PluginMediaType>,
    parameters_json: String,
    reference_metadata_json: String,
}

impl ProviderPriceRequest {
    pub fn new(
        model_id: impl Into<String>,
        parameters_json: impl Into<String>,
        reference_metadata_json: impl Into<String>,
    ) -> Self {
        Self {
            model_id: model_id.into(),
            media_type: None,
            parameters_json: parameters_json.into(),
            reference_metadata_json: reference_metadata_json.into(),
        }
    }

    pub fn with_media_type(mut self, media_type: PluginMediaType) -> Self {
        self.media_type = Some(media_type);
        self
    }

    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    pub fn media_type(&self) -> Option<PluginMediaType> {
        self.media_type
    }

    pub fn parameters_json(&self) -> &str {
        &self.parameters_json
    }

    pub fn reference_metadata_json(&self) -> &str {
        &self.reference_metadata_json
    }
}

pub struct PluginHost {
    engine: Engine,
    interactive_linker: Linker<StoreData>,
    media_linker: Linker<StoreData>,
    browser_linker: Linker<StoreData>,
    config: HostConfig,
    compile_semaphore: Arc<Semaphore>,
    inflight: Arc<Semaphore>,
    live_stores: Arc<Semaphore>,
    compiled: Mutex<HashMap<PackageDigest, Arc<Component>>>,
    state: Mutex<HostState>,
    _ticker: EpochTicker,
}

struct HostState {
    next_generation: u64,
    active: BTreeMap<PluginId, PluginGeneration>,
    generations: BTreeMap<(PluginId, PluginGeneration), PluginHandle>,
}

impl PluginHost {
    pub fn new(config: HostConfig) -> Result<Self, PluginError> {
        let mut engine_config = wasmtime::Config::new();
        engine_config.wasm_component_model(true);
        engine_config.epoch_interruption(true);
        engine_config.consume_fuel(true);
        engine_config.max_wasm_stack(config.max_wasm_stack_bytes);
        let engine = Engine::new(&engine_config).map_err(|_| capability_unavailable())?;

        let mut interactive_linker = Linker::<StoreData>::new(&engine);
        interactive_abi::InteractivePlugin::add_to_linker::<StoreData, HasSelf<StoreData>>(
            &mut interactive_linker,
            |data| data,
        )
        .map_err(|_| capability_unavailable())?;
        let mut media_linker = Linker::<StoreData>::new(&engine);
        media_abi::MediaProviderPlugin::add_to_linker::<StoreData, HasSelf<StoreData>>(
            &mut media_linker,
            |data| data,
        )
        .map_err(|_| capability_unavailable())?;
        let mut browser_linker = Linker::<StoreData>::new(&engine);
        browser_abi::BrowserPlugin::add_to_linker::<StoreData, HasSelf<StoreData>>(
            &mut browser_linker,
            |data| data,
        )
        .map_err(|_| capability_unavailable())?;

        let ticker = EpochTicker::spawn(&engine, &config.runtime, config.epoch_tick);
        let compile_semaphore = Arc::new(Semaphore::new(1));
        let inflight = Arc::new(Semaphore::new(config.max_inflight_calls.max(1)));
        let live_stores = Arc::new(Semaphore::new(config.max_live_stores.max(1)));

        Ok(Self {
            engine,
            interactive_linker,
            media_linker,
            browser_linker,
            config,
            compile_semaphore,
            inflight,
            live_stores,
            compiled: Mutex::new(HashMap::new()),
            state: Mutex::new(HostState {
                next_generation: 0,
                active: BTreeMap::new(),
                generations: BTreeMap::new(),
            }),
            _ticker: ticker,
        })
    }

    pub fn inspect(&self, package: &[u8]) -> Result<InspectedPackage, PluginError> {
        let inspected = inspect_package(package)?;
        let verified = VerifiedPackage::parse(package)?;
        let component = self.component(&verified)?;
        let abi_checked = match inspected.manifest().world() {
            PluginWorld::Interactive => {
                self.check_interactive(&component)?;
                true
            }
            PluginWorld::MediaProvider => {
                self.check_media(&component)?;
                true
            }
            PluginWorld::Browser => {
                self.check_browser(&component)?;
                true
            }
        };
        Ok(InspectedPackage::new(
            inspected.manifest().clone(),
            inspected.digest().clone(),
            inspected.archive_bytes(),
            inspected.unpacked_bytes(),
            inspected.entry_count(),
            abi_checked,
        ))
    }

    pub async fn load(
        &self,
        package: Vec<u8>,
        grants: PermissionGrants,
        services: Arc<dyn HostServices>,
    ) -> Result<PluginHandle, PluginError> {
        let verified = VerifiedPackage::parse(&package)?;
        let manifest = verified.manifest().clone();
        let world = manifest.world();
        let digest = verified.digest().clone();
        let component = self
            .component_async(&verified, self.config.activation_timeout)
            .await?;
        let store_permit = self
            .live_stores
            .clone()
            .try_acquire_owned()
            .map_err(|_| resource_limit())?;
        let generation = self.next_generation();
        let localization = verified.localization()?;
        let scope = PluginScope::new(manifest.id().clone(), digest.clone(), generation, grants);
        let meta = Arc::new(PluginMeta {
            manifest,
            digest,
            generation,
            localization,
            world,
            scope,
            services,
        });
        let world_store = activate_world(
            &self.engine,
            &self.interactive_linker,
            &self.media_linker,
            &self.browser_linker,
            &self.config,
            &component,
            meta.clone(),
        )
        .await?;
        let reactivator = Arc::new(Reactivator {
            engine: self.engine.clone(),
            interactive_linker: self.interactive_linker.clone(),
            media_linker: self.media_linker.clone(),
            browser_linker: self.browser_linker.clone(),
            component,
            config: self.config.clone(),
            live_stores: self.live_stores.clone(),
        });

        let (sender, receiver) = mpsc::channel(self.config.max_queued_calls.max(1));
        let shared = Arc::new(HandleShared {
            meta: meta.clone(),
            state: Mutex::new(PluginState::Active),
            cancel: CancellationToken::new(),
            draining: AtomicBool::new(false),
            faults: Mutex::new(Vec::new()),
            sender,
            inflight: self.inflight.clone(),
            general_timeout: self.config.general_timeout,
            deactivation_timeout: self.config.deactivation_timeout,
            max_call_fuel: self.config.max_call_fuel,
        });
        let handle = PluginHandle {
            shared: shared.clone(),
            task: Arc::new(Mutex::new(None)),
        };
        let task = self.config.runtime.spawn(run_actor(
            Some(world_store),
            Some(store_permit),
            reactivator,
            shared,
            receiver,
        ));
        *handle.lock_task() = Some(task);
        {
            let mut state = self.lock_state();
            state
                .generations
                .insert((meta.manifest.id().clone(), generation), handle.clone());
            state.active.insert(meta.manifest.id().clone(), generation);
        }
        Ok(handle)
    }

    pub async fn unload(&self, id: &PluginId) -> Result<(), PluginError> {
        let generations = {
            let state = self.lock_state();
            state
                .generations
                .keys()
                .filter(|(plugin, _)| plugin == id)
                .map(|(_, generation)| *generation)
                .collect::<Vec<_>>()
        };
        for generation in generations {
            self.unload_generation(id, generation).await?;
        }
        Ok(())
    }

    pub async fn unload_generation(
        &self,
        id: &PluginId,
        generation: PluginGeneration,
    ) -> Result<(), PluginError> {
        let handle = {
            let state = self.lock_state();
            state.generations.get(&(id.clone(), generation)).cloned()
        };
        let Some(handle) = handle else {
            return Ok(());
        };
        handle.begin_shutdown();
        let mut task = handle.take_task();
        if let Some(join) = task.as_mut() {
            let timed_out = tokio::time::timeout(self.config.deactivation_timeout, &mut *join)
                .await
                .is_err();
            if timed_out {
                join.abort();
                if join.await.is_err() {
                    logging::warn!("plugin actor did not stop after abort");
                }
            }
        }
        handle.finish_shutdown();
        {
            let mut state = self.lock_state();
            state.generations.remove(&(id.clone(), generation));
            if state.active.get(id) == Some(&generation) {
                state.active.remove(id);
            }
        }
        handle.scope().revoke_all();
        Ok(())
    }

    pub fn active(&self, id: &PluginId) -> Option<PluginHandle> {
        let state = self.lock_state();
        let generation = state.active.get(id)?;
        state.generations.get(&(id.clone(), *generation)).cloned()
    }

    pub fn list(&self) -> Vec<PluginSummary> {
        let state = self.lock_state();
        state
            .generations
            .values()
            .map(|handle| {
                PluginSummary::new(
                    handle.manifest().clone(),
                    handle.digest().clone(),
                    handle.generation(),
                    handle.state(),
                )
            })
            .collect()
    }

    fn next_generation(&self) -> PluginGeneration {
        let mut state = self.lock_state();
        state.next_generation += 1;
        PluginGeneration::new(state.next_generation)
    }

    fn component(&self, verified: &VerifiedPackage) -> Result<Arc<Component>, PluginError> {
        if let Some(component) = self.cached_component(verified.digest()) {
            return Ok(component);
        }
        let component =
            Arc::new(Component::new(&self.engine, verified.wasm()).map_err(|_| invalid_package())?);
        self.cache_component(verified.digest(), &component);
        Ok(component)
    }

    async fn component_async(
        &self,
        verified: &VerifiedPackage,
        budget: Duration,
    ) -> Result<Arc<Component>, PluginError> {
        if let Some(component) = self.cached_component(verified.digest()) {
            return Ok(component);
        }
        let permit = match tokio::time::timeout(
            budget,
            self.compile_semaphore.clone().acquire_owned(),
        )
        .await
        {
            Err(_) => return Err(timeout_error()),
            Ok(Err(_)) => return Err(capability_unavailable()),
            Ok(Ok(permit)) => permit,
        };
        if let Some(component) = self.cached_component(verified.digest()) {
            return Ok(component);
        }
        let engine = self.engine.clone();
        let wasm = verified.wasm().to_vec();
        let digest = verified.digest().clone();
        let compiled = tokio::time::timeout(
            budget,
            tokio::task::spawn_blocking(move || Component::new(&engine, &wasm)),
        )
        .await;
        drop(permit);
        let component = match compiled {
            Err(_) => return Err(timeout_error()),
            Ok(Err(_)) => return Err(trap_error()),
            Ok(Ok(Err(_))) => return Err(invalid_package()),
            Ok(Ok(Ok(component))) => Arc::new(component),
        };
        self.cache_component(&digest, &component);
        Ok(component)
    }

    fn check_interactive(&self, component: &Component) -> Result<(), PluginError> {
        let pre = self
            .interactive_linker
            .instantiate_pre(component)
            .map_err(|_| incompatible_version())?;
        interactive_abi::InteractivePluginPre::new(pre).map_err(|_| incompatible_version())?;
        Ok(())
    }

    fn check_media(&self, component: &Component) -> Result<(), PluginError> {
        let pre = self
            .media_linker
            .instantiate_pre(component)
            .map_err(|_| incompatible_version())?;
        media_abi::MediaProviderPluginPre::new(pre).map_err(|_| incompatible_version())?;
        Ok(())
    }

    fn check_browser(&self, component: &Component) -> Result<(), PluginError> {
        let pre = self
            .browser_linker
            .instantiate_pre(component)
            .map_err(|_| incompatible_version())?;
        browser_abi::BrowserPluginPre::new(pre).map_err(|_| incompatible_version())?;
        Ok(())
    }

    fn cached_component(&self, digest: &PackageDigest) -> Option<Arc<Component>> {
        self.lock_compiled().get(digest).cloned()
    }

    fn cache_component(&self, digest: &PackageDigest, component: &Arc<Component>) {
        self.lock_compiled()
            .insert(digest.clone(), component.clone());
    }

    fn lock_state(&self) -> MutexGuard<'_, HostState> {
        match self.state.lock() {
            Ok(state) => state,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn lock_compiled(&self) -> MutexGuard<'_, HashMap<PackageDigest, Arc<Component>>> {
        match self.compiled.lock() {
            Ok(compiled) => compiled,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

#[derive(Clone)]
pub struct PluginHandle {
    shared: Arc<HandleShared>,
    task: Arc<Mutex<Option<JoinHandle<()>>>>,
}

struct HandleShared {
    meta: Arc<PluginMeta>,
    state: Mutex<PluginState>,
    cancel: CancellationToken,
    draining: AtomicBool,
    faults: Mutex<Vec<Instant>>,
    sender: mpsc::Sender<Command>,
    inflight: Arc<Semaphore>,
    general_timeout: Duration,
    deactivation_timeout: Duration,
    max_call_fuel: u64,
}

struct PluginMeta {
    manifest: PluginManifest,
    digest: PackageDigest,
    generation: PluginGeneration,
    localization: Localization,
    world: PluginWorld,
    scope: PluginScope,
    services: Arc<dyn HostServices>,
}

struct WorldStore {
    world: WorldInstance,
    store: Store<StoreData>,
}

struct Reactivator {
    engine: Engine,
    interactive_linker: Linker<StoreData>,
    media_linker: Linker<StoreData>,
    browser_linker: Linker<StoreData>,
    component: Arc<Component>,
    config: HostConfig,
    live_stores: Arc<Semaphore>,
}

impl Reactivator {
    async fn activate(
        &self,
        meta: Arc<PluginMeta>,
    ) -> Result<(WorldStore, OwnedSemaphorePermit), PluginError> {
        let store_permit = match tokio::time::timeout(
            self.config.activation_timeout,
            self.live_stores.clone().acquire_owned(),
        )
        .await
        {
            Err(_) => return Err(timeout_error()),
            Ok(Err(_)) => return Err(capability_unavailable()),
            Ok(Ok(permit)) => permit,
        };
        let world_store = activate_world(
            &self.engine,
            &self.interactive_linker,
            &self.media_linker,
            &self.browser_linker,
            &self.config,
            &self.component,
            meta,
        )
        .await?;
        Ok((world_store, store_permit))
    }
}

fn new_store(
    engine: &Engine,
    config: &HostConfig,
    meta: Arc<PluginMeta>,
) -> Result<Store<StoreData>, PluginError> {
    let data = StoreData {
        meta,
        call: None,
        limits: MemoryLimiter::new(config.max_memory_bytes),
    };
    let mut store = Store::new(engine, data);
    store.limiter(|data| data.limiter());
    store
        .set_fuel(config.max_call_fuel)
        .map_err(|_| capability_unavailable())?;
    store.set_hostcall_fuel(HOSTCALL_FUEL);
    store.set_max_component_handles(MAX_COMPONENT_HANDLES);
    store
        .fuel_async_yield_interval(Some(1_000_000))
        .map_err(|_| capability_unavailable())?;
    store.set_epoch_deadline(u64::MAX / 2);
    store.epoch_deadline_callback(|mut context| {
        let data = context.data_mut();
        match data.call.as_ref() {
            Some(call)
                if call.cancellation().is_cancelled() || Instant::now() >= call.deadline() =>
            {
                Ok(UpdateDeadline::Interrupt)
            }
            _ => Ok(UpdateDeadline::Continue(1)),
        }
    });
    Ok(store)
}

async fn activate_world(
    engine: &Engine,
    interactive_linker: &Linker<StoreData>,
    media_linker: &Linker<StoreData>,
    browser_linker: &Linker<StoreData>,
    config: &HostConfig,
    component: &Component,
    meta: Arc<PluginMeta>,
) -> Result<WorldStore, PluginError> {
    let mut store = new_store(engine, config, meta.clone())?;
    let call = CallContext::new(
        meta.manifest.id().clone(),
        meta.digest.clone(),
        meta.generation,
        CallPurpose::Activate,
        Instant::now() + config.activation_timeout,
        CancellationToken::new(),
    );
    store.data_mut().begin_call(call.clone());
    store.set_epoch_deadline(1);

    let world = match meta.world {
        PluginWorld::Interactive => {
            let pre = interactive_linker
                .instantiate_pre(component)
                .map_err(|_| incompatible_version())?;
            let pre = interactive_abi::InteractivePluginPre::new(pre)
                .map_err(|_| incompatible_version())?;
            let bindings = match pre.instantiate_async(&mut store).await {
                Ok(bindings) => bindings,
                Err(error) => {
                    let exceeded = store.data().limits.exceeded();
                    return Err(classify_call_error(&error, &call, exceeded));
                }
            };
            reset_fuel(&mut store, config.max_call_fuel);
            let activated = tokio::time::timeout(
                config.activation_timeout,
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_activate(&mut store),
            )
            .await;
            store.data_mut().call = None;
            match activated {
                Err(_) => return Err(timeout_error()),
                Ok(Ok(Ok(()))) => {}
                Ok(Ok(Err(failure))) => {
                    return Err(guest_failure(meta.as_ref(), interactive_failure(failure)));
                }
                Ok(Err(error)) => {
                    let exceeded = store.data().limits.exceeded();
                    return Err(classify_call_error(&error, &call, exceeded));
                }
            }
            WorldInstance::Interactive(bindings)
        }
        PluginWorld::MediaProvider => {
            let pre = media_linker
                .instantiate_pre(component)
                .map_err(|_| incompatible_version())?;
            let pre =
                media_abi::MediaProviderPluginPre::new(pre).map_err(|_| incompatible_version())?;
            let bindings = match pre.instantiate_async(&mut store).await {
                Ok(bindings) => bindings,
                Err(error) => {
                    let exceeded = store.data().limits.exceeded();
                    return Err(classify_call_error(&error, &call, exceeded));
                }
            };
            reset_fuel(&mut store, config.max_call_fuel);
            let activated = tokio::time::timeout(
                config.activation_timeout,
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_activate(&mut store),
            )
            .await;
            store.data_mut().call = None;
            match activated {
                Err(_) => return Err(timeout_error()),
                Ok(Ok(Ok(()))) => {}
                Ok(Ok(Err(failure))) => {
                    return Err(guest_failure(meta.as_ref(), media_failure(failure)));
                }
                Ok(Err(error)) => {
                    let exceeded = store.data().limits.exceeded();
                    return Err(classify_call_error(&error, &call, exceeded));
                }
            }
            WorldInstance::Media(bindings)
        }
        PluginWorld::Browser => {
            let pre = browser_linker
                .instantiate_pre(component)
                .map_err(|_| incompatible_version())?;
            let pre =
                browser_abi::BrowserPluginPre::new(pre).map_err(|_| incompatible_version())?;
            let bindings = match pre.instantiate_async(&mut store).await {
                Ok(bindings) => bindings,
                Err(error) => {
                    let exceeded = store.data().limits.exceeded();
                    return Err(classify_call_error(&error, &call, exceeded));
                }
            };
            reset_fuel(&mut store, config.max_call_fuel);
            let activated = tokio::time::timeout(
                config.activation_timeout,
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_activate(&mut store),
            )
            .await;
            store.data_mut().call = None;
            match activated {
                Err(_) => return Err(timeout_error()),
                Ok(Ok(Ok(()))) => {}
                Ok(Ok(Err(failure))) => {
                    return Err(guest_failure(meta.as_ref(), browser_failure(failure)));
                }
                Ok(Err(error)) => {
                    let exceeded = store.data().limits.exceeded();
                    return Err(classify_call_error(&error, &call, exceeded));
                }
            }
            WorldInstance::Browser(bindings)
        }
    };
    Ok(WorldStore { store, world })
}

impl PluginHandle {
    pub fn id(&self) -> &PluginId {
        self.shared.meta.manifest.id()
    }

    pub fn manifest(&self) -> &PluginManifest {
        &self.shared.meta.manifest
    }

    pub fn digest(&self) -> &PackageDigest {
        &self.shared.meta.digest
    }

    pub fn generation(&self) -> PluginGeneration {
        self.shared.meta.generation
    }

    pub fn state(&self) -> PluginState {
        self.shared.state()
    }

    pub fn scope(&self) -> &PluginScope {
        &self.shared.meta.scope
    }

    pub fn translate(&self, locale: &str, key: &str) -> Option<String> {
        self.shared
            .meta
            .localization
            .translate(locale, key)
            .map(ToOwned::to_owned)
    }

    pub async fn render_settings(
        &self,
        cancel: CancellationToken,
    ) -> Result<UiSnapshot, PluginError> {
        if !self.manifest().contributions().settings_page() {
            return Err(capability_unavailable());
        }
        self.request(CallPurpose::RenderSettings, cancel, |context, reply| {
            Command::RenderSettings { context, reply }
        })
        .await
    }

    pub async fn settings_event(
        &self,
        event: UiEvent,
        cancel: CancellationToken,
    ) -> Result<UiSnapshot, PluginError> {
        if !self.manifest().contributions().settings_page() {
            return Err(capability_unavailable());
        }
        self.request(CallPurpose::SettingsEvent, cancel, move |context, reply| {
            Command::SettingsEvent {
                context,
                event,
                reply,
            }
        })
        .await
    }

    pub async fn invoke_node_action(
        &self,
        action_id: &str,
        input: NodeActionInput,
        cancel: CancellationToken,
    ) -> Result<(), PluginError> {
        let action_id = action_id.to_owned();
        self.request(CallPurpose::NodeAction, cancel, move |context, reply| {
            Command::InvokeNodeAction {
                context,
                action_id,
                input,
                reply,
            }
        })
        .await
    }

    pub async fn notify_host_event(&self, event: HostEvent) -> Result<(), PluginError> {
        let cancel = CancellationToken::new();
        self.request(CallPurpose::HostEvent, cancel, move |context, reply| {
            Command::NotifyHostEvent {
                context,
                event,
                reply,
            }
        })
        .await
    }

    pub fn provider(&self, provider_id: &str) -> Result<ProviderHandle, PluginError> {
        if self.state() != PluginState::Active {
            return Err(stale_handle());
        }
        if self.shared.meta.world != PluginWorld::MediaProvider {
            return Err(capability_unavailable());
        }
        let declared = self
            .manifest()
            .contributions()
            .media_providers()
            .iter()
            .any(|provider| provider.id() == provider_id);
        if !declared {
            return Err(PluginError::new(PluginErrorCode::PermissionDenied));
        }
        Ok(ProviderHandle {
            handle: self.clone(),
            provider_id: provider_id.to_owned(),
        })
    }

    async fn request<T>(
        &self,
        purpose: CallPurpose,
        cancel: CancellationToken,
        build: impl FnOnce(CallContext, oneshot::Sender<Result<T, PluginError>>) -> Command,
    ) -> Result<T, PluginError> {
        if self.state() != PluginState::Active {
            return Err(stale_handle());
        }
        let deadline = Instant::now() + self.shared.general_timeout;
        let context = CallContext::new(
            self.id().clone(),
            self.digest().clone(),
            self.generation(),
            purpose,
            deadline,
            cancel.clone(),
        );
        let permit = match tokio::time::timeout_at(
            deadline.into(),
            self.shared.inflight.clone().acquire_owned(),
        )
        .await
        {
            Err(_) => return Err(timeout_error()),
            Ok(Err(_)) => return Err(stale_handle()),
            Ok(Ok(permit)) => permit,
        };
        let (sender, receiver) = oneshot::channel();
        match self.shared.sender.try_send(build(context, sender)) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => return Err(resource_limit()),
            Err(mpsc::error::TrySendError::Closed(_)) => return Err(stale_handle()),
        }
        let result = tokio::select! {
            biased;
            reply = receiver => match reply {
                Ok(result) => result,
                Err(_) => Err(stale_handle()),
            },
            () = cancel.cancelled() => Err(cancelled_error()),
            () = tokio::time::sleep_until(deadline.into()) => Err(timeout_error()),
        };
        drop(permit);
        result
    }

    fn begin_shutdown(&self) {
        {
            let mut state = self.shared.lock_state();
            if matches!(*state, PluginState::Active | PluginState::Pending) {
                *state = PluginState::Draining;
            }
        }
        self.shared.draining.store(true, Ordering::Relaxed);
        self.shared.cancel.cancel();
    }

    fn finish_shutdown(&self) {
        let mut state = self.shared.lock_state();
        if *state != PluginState::Faulted {
            *state = PluginState::Disabled;
        }
    }

    fn take_task(&self) -> Option<JoinHandle<()>> {
        self.lock_task().take()
    }

    fn lock_task(&self) -> MutexGuard<'_, Option<JoinHandle<()>>> {
        match self.task.lock() {
            Ok(task) => task,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

impl HandleShared {
    fn state(&self) -> PluginState {
        *self.lock_state()
    }

    fn lock_state(&self) -> MutexGuard<'_, PluginState> {
        match self.state.lock() {
            Ok(state) => state,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn mark_faulted(&self) {
        let mut state = self.lock_state();
        if *state == PluginState::Active || *state == PluginState::Pending {
            *state = PluginState::Draining;
        }
        if *state == PluginState::Draining {
            *state = PluginState::Faulted;
        }
    }

    fn lock_faults(&self) -> MutexGuard<'_, Vec<Instant>> {
        match self.faults.lock() {
            Ok(faults) => faults,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn record_fault(&self) -> bool {
        let now = Instant::now();
        let latched = {
            let mut faults = self.lock_faults();
            faults.retain(|recorded| now.saturating_duration_since(*recorded) < FAULT_WINDOW);
            faults.push(now);
            faults.len() >= FAULT_LIMIT
        };
        if latched && !self.draining.load(Ordering::Relaxed) {
            self.mark_faulted();
        }
        latched
    }

    fn mark_disabled(&self) {
        let mut state = self.lock_state();
        if *state != PluginState::Faulted {
            *state = PluginState::Disabled;
        }
    }
}

#[derive(Clone)]
pub struct ProviderHandle {
    handle: PluginHandle,
    provider_id: String,
}

impl ProviderHandle {
    pub fn provider_id(&self) -> &str {
        &self.provider_id
    }

    pub async fn bind(
        &self,
        binding: ProviderBinding,
        cancel: CancellationToken,
    ) -> Result<ProviderCatalog, PluginError> {
        if binding.provider_id() != self.provider_id.as_str() {
            return Err(PluginError::new(PluginErrorCode::PermissionDenied));
        }
        let provider_id = self.provider_id.clone();
        self.handle
            .request(CallPurpose::ProviderBind, cancel, move |context, reply| {
                Command::ProviderBind {
                    context,
                    provider_id,
                    binding,
                    reply,
                }
            })
            .await
    }

    pub async fn generate(
        &self,
        request: ProviderGenerateRequest,
        cancel: CancellationToken,
    ) -> Result<ProviderSubmission, PluginError> {
        self.handle
            .request(
                CallPurpose::ProviderGenerate,
                cancel,
                move |context, reply| Command::ProviderGenerate {
                    context,
                    request,
                    reply,
                },
            )
            .await
    }

    pub async fn resume(
        &self,
        task: ProviderTaskData,
        cancel: CancellationToken,
    ) -> Result<ProviderPoll, PluginError> {
        self.handle
            .request(
                CallPurpose::ProviderResume,
                cancel,
                move |context, reply| Command::ProviderResume {
                    context,
                    task,
                    reply,
                },
            )
            .await
    }

    pub async fn cancel(
        &self,
        task: ProviderTaskData,
        cancel: CancellationToken,
    ) -> Result<ProviderCancelOutcome, PluginError> {
        self.handle
            .request(
                CallPurpose::ProviderCancel,
                cancel,
                move |context, reply| Command::ProviderCancel {
                    context,
                    task,
                    reply,
                },
            )
            .await
    }

    pub async fn price(
        &self,
        request: ProviderPriceRequest,
        cancel: CancellationToken,
    ) -> Result<Option<String>, PluginError> {
        self.handle
            .request(CallPurpose::ProviderPrice, cancel, move |context, reply| {
                Command::ProviderPrice {
                    context,
                    request,
                    reply,
                }
            })
            .await
    }

    pub async fn balance(&self, cancel: CancellationToken) -> Result<Option<String>, PluginError> {
        self.handle
            .request(CallPurpose::ProviderBalance, cancel, |context, reply| {
                Command::ProviderBalance { context, reply }
            })
            .await
    }
}

enum Command {
    RenderSettings {
        context: CallContext,
        reply: oneshot::Sender<Result<UiSnapshot, PluginError>>,
    },
    SettingsEvent {
        context: CallContext,
        event: UiEvent,
        reply: oneshot::Sender<Result<UiSnapshot, PluginError>>,
    },
    InvokeNodeAction {
        context: CallContext,
        action_id: String,
        input: NodeActionInput,
        reply: oneshot::Sender<Result<(), PluginError>>,
    },
    NotifyHostEvent {
        context: CallContext,
        event: HostEvent,
        reply: oneshot::Sender<Result<(), PluginError>>,
    },
    ProviderBind {
        context: CallContext,
        provider_id: String,
        binding: ProviderBinding,
        reply: oneshot::Sender<Result<ProviderCatalog, PluginError>>,
    },
    ProviderGenerate {
        context: CallContext,
        request: ProviderGenerateRequest,
        reply: oneshot::Sender<Result<ProviderSubmission, PluginError>>,
    },
    ProviderResume {
        context: CallContext,
        task: ProviderTaskData,
        reply: oneshot::Sender<Result<ProviderPoll, PluginError>>,
    },
    ProviderCancel {
        context: CallContext,
        task: ProviderTaskData,
        reply: oneshot::Sender<Result<ProviderCancelOutcome, PluginError>>,
    },
    ProviderPrice {
        context: CallContext,
        request: ProviderPriceRequest,
        reply: oneshot::Sender<Result<Option<String>, PluginError>>,
    },
    ProviderBalance {
        context: CallContext,
        reply: oneshot::Sender<Result<Option<String>, PluginError>>,
    },
}

impl Command {
    fn context(&self) -> &CallContext {
        match self {
            Command::RenderSettings { context, .. }
            | Command::SettingsEvent { context, .. }
            | Command::InvokeNodeAction { context, .. }
            | Command::NotifyHostEvent { context, .. }
            | Command::ProviderBind { context, .. }
            | Command::ProviderGenerate { context, .. }
            | Command::ProviderResume { context, .. }
            | Command::ProviderCancel { context, .. }
            | Command::ProviderPrice { context, .. }
            | Command::ProviderBalance { context, .. } => context,
        }
    }

    fn reject(self, error: PluginError) {
        match self {
            Command::RenderSettings { reply, .. } => send_reply(reply, Err(error)),
            Command::SettingsEvent { reply, .. } => send_reply(reply, Err(error)),
            Command::InvokeNodeAction { reply, .. } => send_reply(reply, Err(error)),
            Command::NotifyHostEvent { reply, .. } => send_reply(reply, Err(error)),
            Command::ProviderBind { reply, .. } => send_reply(reply, Err(error)),
            Command::ProviderGenerate { reply, .. } => send_reply(reply, Err(error)),
            Command::ProviderResume { reply, .. } => send_reply(reply, Err(error)),
            Command::ProviderCancel { reply, .. } => send_reply(reply, Err(error)),
            Command::ProviderPrice { reply, .. } => send_reply(reply, Err(error)),
            Command::ProviderBalance { reply, .. } => send_reply(reply, Err(error)),
        }
    }
}

enum WorldInstance {
    Interactive(interactive_abi::InteractivePlugin),
    Media(media_abi::MediaProviderPlugin),
    Browser(browser_abi::BrowserPlugin),
}

enum CallOutcome<T> {
    Guest(wasmtime::Result<Result<T, GuestFailure>>),
    Cancelled,
    TimedOut,
    Stopped,
}

struct GuestFailure {
    code: String,
    detail_key: Option<String>,
}

async fn run_actor(
    mut active: Option<WorldStore>,
    mut store_permit: Option<OwnedSemaphorePermit>,
    reactivator: Arc<Reactivator>,
    shared: Arc<HandleShared>,
    mut receiver: mpsc::Receiver<Command>,
) {
    let mut revision: u64 = 0;
    let mut last_tree: Option<UiTree> = None;
    'actor: loop {
        let command = tokio::select! {
            biased;
            () = shared.cancel.cancelled() => {
                drain_queue(&mut receiver);
                match active.as_mut() {
                    Some(world_store) => {
                        shutdown_actor(&mut world_store.store, &world_store.world, &shared).await;
                    }
                    None => shared.mark_disabled(),
                }
                break 'actor;
            }
            command = receiver.recv() => match command {
                Some(command) => command,
                None => break 'actor,
            },
        };
        if shared.draining.load(Ordering::Relaxed) {
            command.reject(cancelled_error());
            continue;
        }
        if let Err(error) = command.context().check() {
            command.reject(error);
            continue;
        }
        if active.is_none() {
            match reactivator.activate(shared.meta.clone()).await {
                Ok((world_store, permit)) => {
                    active = Some(world_store);
                    store_permit = Some(permit);
                }
                Err(error) => {
                    let draining = shared.draining.load(Ordering::Relaxed);
                    let latched = !draining && shared.record_fault();
                    drain_queue(&mut receiver);
                    command.reject(error);
                    if draining {
                        shared.mark_disabled();
                        break 'actor;
                    }
                    if latched {
                        break 'actor;
                    }
                    continue;
                }
            }
            if shared.draining.load(Ordering::Relaxed) {
                command.reject(cancelled_error());
                continue;
            }
            if let Err(error) = command.context().check() {
                command.reject(error);
                continue;
            }
        }
        let mut drop_store = false;
        let mut stop = false;
        let Some(world_store) = active.as_mut() else {
            continue;
        };
        let store = &mut world_store.store;
        let world = &world_store.world;
        match command {
            Command::RenderSettings { context, reply } => {
                if matches!(world, WorldInstance::Media(_)) {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                }
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    async {
                        match world {
                            WorldInstance::Interactive(bindings) => bindings
                                .openflow_plugin_guest_ui()
                                .call_render_settings(&mut *store)
                                .await
                                .map(|result| result.map_err(interactive_failure)),
                            WorldInstance::Browser(bindings) => bindings
                                .openflow_plugin_guest_ui()
                                .call_render_settings(&mut *store)
                                .await
                                .map(|result| result.map_err(browser_failure)),
                            WorldInstance::Media(_) => Ok(Err(GuestFailure {
                                code: PluginErrorCode::CapabilityUnavailable.as_str().to_owned(),
                                detail_key: None,
                            })),
                        }
                    },
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(json))) => match UiTree::parse(&json) {
                        Ok(tree) => {
                            revision = revision.saturating_add(1);
                            last_tree = Some(tree.clone());
                            send_reply(reply, Ok(UiSnapshot::new(revision, tree)));
                        }
                        Err(error) => send_reply(reply, Err(error)),
                    },
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::SettingsEvent {
                context,
                event,
                reply,
            } => {
                if matches!(world, WorldInstance::Media(_)) {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                }
                if event.revision() != revision {
                    send_reply(reply, Err(stale_handle()));
                    continue;
                }
                let Some(tree) = last_tree.as_ref() else {
                    send_reply(reply, Err(stale_handle()));
                    continue;
                };
                if let Err(error) = event.validate(tree) {
                    send_reply(reply, Err(error));
                    continue;
                }
                let event_json = match serialize_ui_event(&event) {
                    Ok(json) => json,
                    Err(error) => {
                        send_reply(reply, Err(error));
                        continue;
                    }
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    async {
                        match world {
                            WorldInstance::Interactive(bindings) => bindings
                                .openflow_plugin_guest_ui()
                                .call_on_settings_event(&mut *store, &event_json)
                                .await
                                .map(|result| result.map_err(interactive_failure)),
                            WorldInstance::Browser(bindings) => bindings
                                .openflow_plugin_guest_ui()
                                .call_on_settings_event(&mut *store, &event_json)
                                .await
                                .map(|result| result.map_err(browser_failure)),
                            WorldInstance::Media(_) => Ok(Err(GuestFailure {
                                code: PluginErrorCode::CapabilityUnavailable.as_str().to_owned(),
                                detail_key: None,
                            })),
                        }
                    },
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(json))) => match UiTree::parse(&json) {
                        Ok(tree) => {
                            revision = revision.saturating_add(1);
                            last_tree = Some(tree.clone());
                            send_reply(reply, Ok(UiSnapshot::new(revision, tree)));
                        }
                        Err(error) => send_reply(reply, Err(error)),
                    },
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::InvokeNodeAction {
                context,
                action_id,
                input,
                reply,
            } => {
                if matches!(world, WorldInstance::Media(_)) {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                }
                let binding = match shared.meta.scope.resolve_node(input.node()) {
                    Ok(binding) => binding,
                    Err(error) => {
                        send_reply(reply, Err(error));
                        continue;
                    }
                };
                if binding.action_id() != Some(action_id.as_str())
                    || binding.media_type() != input.media_type()
                {
                    send_reply(reply, Err(permission_denied()));
                    continue;
                }
                let contribution = shared
                    .meta
                    .manifest
                    .contributions()
                    .node_actions()
                    .iter()
                    .find(|contribution| contribution.id() == action_id);
                let Some(contribution) = contribution else {
                    send_reply(reply, Err(permission_denied()));
                    continue;
                };
                if !contribution.node_types().contains(&input.media_type()) {
                    send_reply(reply, Err(permission_denied()));
                    continue;
                }
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    async {
                        match world {
                            WorldInstance::Interactive(bindings) => {
                                let action_input =
                                    interactive_abi::openflow::plugin::types::ActionInput {
                                        node: interactive_abi::openflow::plugin::types::NodeLease {
                                            token: input.node().token().to_owned(),
                                        },
                                        media_type: interactive_media_type(input.media_type()),
                                    };
                                bindings
                                    .openflow_plugin_guest_node_actions()
                                    .call_invoke(&mut *store, &action_id, &action_input)
                                    .await
                                    .map(|result| result.map_err(interactive_failure))
                            }
                            WorldInstance::Browser(bindings) => {
                                let action_input =
                                    browser_abi::openflow::plugin::types::ActionInput {
                                        node: browser_abi::openflow::plugin::types::NodeLease {
                                            token: input.node().token().to_owned(),
                                        },
                                        media_type: browser_media_type(input.media_type()),
                                    };
                                bindings
                                    .openflow_plugin_guest_node_actions()
                                    .call_invoke(&mut *store, &action_id, &action_input)
                                    .await
                                    .map(|result| result.map_err(browser_failure))
                            }
                            WorldInstance::Media(_) => Ok(Err(GuestFailure {
                                code: PluginErrorCode::CapabilityUnavailable.as_str().to_owned(),
                                detail_key: None,
                            })),
                        }
                    },
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(()))) => send_reply(reply, Ok(())),
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::NotifyHostEvent {
                context,
                event,
                reply,
            } => {
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    async {
                        match world {
                            WorldInstance::Interactive(bindings) => {
                                let event = interactive_host_event(event);
                                bindings
                                    .openflow_plugin_guest_lifecycle()
                                    .call_on_host_event(&mut *store, &event)
                                    .await
                                    .map(|result| result.map_err(interactive_failure))
                            }
                            WorldInstance::Media(bindings) => {
                                let event = media_host_event(event);
                                bindings
                                    .openflow_plugin_guest_lifecycle()
                                    .call_on_host_event(&mut *store, &event)
                                    .await
                                    .map(|result| result.map_err(media_failure))
                            }
                            WorldInstance::Browser(bindings) => {
                                let event = browser_host_event(event);
                                bindings
                                    .openflow_plugin_guest_lifecycle()
                                    .call_on_host_event(&mut *store, &event)
                                    .await
                                    .map(|result| result.map_err(browser_failure))
                            }
                        }
                    },
                    std::convert::identity,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(()))) => send_reply(reply, Ok(())),
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::ProviderBind {
                context,
                provider_id,
                binding,
                reply,
            } => {
                let WorldInstance::Media(bindings) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                if binding.provider_id() != provider_id.as_str() {
                    send_reply(reply, Err(permission_denied()));
                    continue;
                }
                let guest_binding =
                    media_abi::exports::openflow::plugin::guest_media_provider::Binding {
                        provider_id,
                        settings_json: binding.settings_json().to_owned(),
                    };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    bindings
                        .openflow_plugin_guest_media_provider()
                        .call_bind(&mut *store, &guest_binding),
                    media_failure,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(catalog))) => {
                        send_reply(reply, Ok(provider_catalog(catalog)));
                    }
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::ProviderGenerate {
                context,
                request,
                reply,
            } => {
                let WorldInstance::Media(bindings) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                let mut references = Vec::with_capacity(request.references().len());
                let mut reference_error = None;
                for reference in request.references() {
                    match shared.meta.scope.resolve_media(reference.media()) {
                        Ok(binding) if binding.media_type() == reference.media_type() => {
                            references.push(media_abi::openflow::plugin::types::Reference {
                                role: reference.role().to_owned(),
                                media: media_abi::openflow::plugin::types::MediaHandle {
                                    token: reference.media().token().to_owned(),
                                },
                                media_type: media_media_type(reference.media_type()),
                            });
                        }
                        Ok(_) => {
                            reference_error = Some(permission_denied());
                            break;
                        }
                        Err(error) => {
                            reference_error = Some(error);
                            break;
                        }
                    }
                }
                if let Some(error) = reference_error {
                    send_reply(reply, Err(error));
                    continue;
                }
                let guest_request =
                    media_abi::exports::openflow::plugin::guest_media_provider::GenerateRequest {
                        model_id: request.model_id().to_owned(),
                        media_type: media_media_type(request.media_type()),
                        prompt: request.prompt().to_owned(),
                        negative_prompt: request.negative_prompt().map(ToOwned::to_owned),
                        mode: request.mode().to_owned(),
                        parameters_json: request.parameters_json().to_owned(),
                        references,
                        reference_order: request.reference_order().to_vec(),
                    };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    bindings
                        .openflow_plugin_guest_media_provider()
                        .call_generate(&mut *store, &guest_request),
                    media_failure,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(submission))) => {
                        send_reply(reply, Ok(provider_submission(submission)));
                    }
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::ProviderResume {
                context,
                task,
                reply,
            } => {
                let WorldInstance::Media(bindings) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                let guest_task = media_task_data(task);
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    bindings
                        .openflow_plugin_guest_media_provider()
                        .call_resume(&mut *store, &guest_task),
                    media_failure,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(poll))) => {
                        send_reply(reply, Ok(provider_poll(poll)));
                    }
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::ProviderCancel {
                context,
                task,
                reply,
            } => {
                let WorldInstance::Media(bindings) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                let guest_task = media_task_data(task);
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    bindings
                        .openflow_plugin_guest_media_provider()
                        .call_cancel(&mut *store, &guest_task),
                    media_failure,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(cancel_outcome))) => {
                        send_reply(reply, Ok(provider_cancel_outcome(cancel_outcome)));
                    }
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::ProviderPrice {
                context,
                request,
                reply,
            } => {
                let WorldInstance::Media(bindings) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                let guest_request =
                    media_abi::exports::openflow::plugin::guest_media_provider::PriceRequest {
                        model_id: request.model_id().to_owned(),
                        media_type: request.media_type().map(media_media_type),
                        parameters_json: request.parameters_json().to_owned(),
                        reference_metadata_json: request.reference_metadata_json().to_owned(),
                    };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    bindings
                        .openflow_plugin_guest_media_provider()
                        .call_price(&mut *store, &guest_request),
                    media_failure,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(price))) => send_reply(reply, Ok(price)),
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
            Command::ProviderBalance { context, reply } => {
                let WorldInstance::Media(bindings) = world else {
                    send_reply(reply, Err(capability_unavailable()));
                    continue;
                };
                start_call(store, &shared, context.clone());
                let outcome = race_call(
                    &shared,
                    &context,
                    bindings
                        .openflow_plugin_guest_media_provider()
                        .call_balance(&mut *store),
                    media_failure,
                )
                .await;
                store.data_mut().call = None;
                match outcome {
                    CallOutcome::Guest(Ok(Ok(balance))) => send_reply(reply, Ok(balance)),
                    CallOutcome::Guest(Ok(Err(failure))) => {
                        send_reply(reply, Err(guest_failure(shared.meta.as_ref(), failure)));
                    }
                    CallOutcome::Guest(Err(error)) => {
                        let exceeded = store.data().limits.exceeded();
                        let error = classify_call_error(&error, &context, exceeded);
                        if error.code() != PluginErrorCode::Cancelled {
                            stop = shared.record_fault();
                        }
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(error));
                    }
                    CallOutcome::Cancelled => {
                        drop_store = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                    CallOutcome::TimedOut => {
                        drop_store = true;
                        stop = shared.record_fault();
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(timeout_error()));
                    }
                    CallOutcome::Stopped => {
                        stop = true;
                        drain_queue(&mut receiver);
                        send_reply(reply, Err(cancelled_error()));
                    }
                }
            }
        }
        if drop_store {
            active = None;
            store_permit = None;
            last_tree = None;
        }
        if stop {
            break 'actor;
        }
    }
    drop(store_permit);
}

async fn shutdown_actor(
    store: &mut Store<StoreData>,
    world: &WorldInstance,
    shared: &Arc<HandleShared>,
) {
    let call = CallContext::new(
        shared.meta.manifest.id().clone(),
        shared.meta.digest.clone(),
        shared.meta.generation,
        CallPurpose::Deactivate,
        Instant::now() + shared.deactivation_timeout,
        CancellationToken::new(),
    );
    store.data_mut().begin_call(call.clone());
    reset_fuel(store, shared.max_call_fuel);
    store.set_epoch_deadline(1);
    let result = match world {
        WorldInstance::Interactive(bindings) => {
            tokio::time::timeout(
                shared.deactivation_timeout,
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_deactivate(&mut *store),
            )
            .await
        }
        WorldInstance::Media(bindings) => {
            tokio::time::timeout(
                shared.deactivation_timeout,
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_deactivate(&mut *store),
            )
            .await
        }
        WorldInstance::Browser(bindings) => {
            tokio::time::timeout(
                shared.deactivation_timeout,
                bindings
                    .openflow_plugin_guest_lifecycle()
                    .call_deactivate(&mut *store),
            )
            .await
        }
    };
    store.data_mut().call = None;
    if result.is_err() {
        logging::warn!(
            plugin_id = %shared.meta.manifest.id(),
            generation = shared.meta.generation.get(),
            "plugin deactivation exceeded its budget"
        );
    }
    shared.mark_disabled();
}

async fn race_call<T, E, F>(
    shared: &HandleShared,
    call: &CallContext,
    future: F,
    map_failure: impl FnOnce(E) -> GuestFailure,
) -> CallOutcome<T>
where
    F: Future<Output = wasmtime::Result<Result<T, E>>>,
{
    tokio::select! {
        biased;
        () = shared.cancel.cancelled() => CallOutcome::Stopped,
        () = call.cancellation().cancelled() => CallOutcome::Cancelled,
        () = tokio::time::sleep_until(call.deadline().into()) => CallOutcome::TimedOut,
        result = future => CallOutcome::Guest(result.map(|result| result.map_err(map_failure))),
    }
}

fn start_call(store: &mut Store<StoreData>, shared: &HandleShared, context: CallContext) {
    reset_fuel(store, shared.max_call_fuel);
    store.data_mut().begin_call(context);
    store.set_epoch_deadline(1);
}

fn reset_fuel(store: &mut Store<StoreData>, fuel: u64) {
    if let Err(error) = store.set_fuel(fuel) {
        logging::warn!(error = %error, "failed to reset plugin fuel");
    }
}

fn drain_queue(receiver: &mut mpsc::Receiver<Command>) {
    while let Ok(command) = receiver.try_recv() {
        command.reject(cancelled_error());
    }
}

fn send_reply<T>(reply: oneshot::Sender<Result<T, PluginError>>, result: Result<T, PluginError>) {
    if reply.send(result).is_err() {
        logging::debug!("plugin call reply receiver dropped");
    }
}

struct StoreData {
    meta: Arc<PluginMeta>,
    call: Option<CallContext>,
    limits: MemoryLimiter,
}

impl StoreData {
    fn limiter(&mut self) -> &mut dyn ResourceLimiter {
        &mut self.limits
    }

    fn begin_call(&mut self, context: CallContext) {
        self.limits.exceeded.store(false, Ordering::Relaxed);
        self.call = Some(context);
    }

    fn require_call(&self) -> wasmtime::Result<CallContext> {
        self.call
            .clone()
            .ok_or_else(|| wasmtime::Error::msg("host call outside guest invocation"))
    }

    fn require_browser_call(&self) -> wasmtime::Result<Result<CallContext, PluginError>> {
        let call = self.require_call()?;
        if !matches!(
            call.purpose(),
            CallPurpose::NodeAction | CallPurpose::HostEvent
        ) {
            return Ok(Err(permission_denied()));
        }
        Ok(Ok(call))
    }

    async fn host_get_config(&mut self) -> wasmtime::Result<Result<ConfigSnapshot, PluginError>> {
        let call = self.require_call()?;
        let services = self.meta.services.clone();
        Ok(services.get_config(&call).await)
    }

    async fn host_set_config(
        &mut self,
        expected_revision: String,
        json: String,
    ) -> wasmtime::Result<Result<ConfigSnapshot, PluginError>> {
        let call = self.require_call()?;
        if call.purpose() == CallPurpose::Activate {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        Ok(services.set_config(&call, expected_revision, json).await)
    }

    async fn host_read_input(
        &mut self,
        node: NodeLease,
    ) -> wasmtime::Result<Result<GuestNodeInput, PluginError>> {
        let call = self.require_call()?;
        if call.purpose() != CallPurpose::NodeAction {
            return Ok(Err(permission_denied()));
        }
        let binding = match self.meta.scope.resolve_node(&node) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        if !self
            .meta
            .scope
            .grants()
            .allows_node_read(binding.media_type())
        {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        let input = match services.read_node_input(&call, &binding).await {
            Ok(input) => input,
            Err(error) => return Ok(Err(error)),
        };
        let mut references = Vec::with_capacity(input.references().len());
        for reference in input.references() {
            match self.meta.scope.issue_media(reference.media().clone()) {
                Ok(handle) => references.push(GuestReference {
                    role: reference.role().to_owned(),
                    token: handle.token().to_owned(),
                    media_type: reference.media_type(),
                }),
                Err(error) => return Ok(Err(error)),
            }
        }
        Ok(Ok(GuestNodeInput {
            prompt: input.prompt().to_owned(),
            references,
        }))
    }

    async fn host_set_status(
        &mut self,
        node: NodeLease,
        label_key: String,
        cancellable: bool,
    ) -> wasmtime::Result<Result<(), PluginError>> {
        let call = self.require_call()?;
        if call.purpose() != CallPurpose::NodeAction {
            return Ok(Err(permission_denied()));
        }
        let binding = match self.meta.scope.resolve_node(&node) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        if !self.status_allowed(&binding) {
            return Ok(Err(permission_denied()));
        }
        if self.meta.localization.translate("en", &label_key).is_none() {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        Ok(services
            .set_node_status(&call, &binding, label_key, cancellable)
            .await)
    }

    async fn host_clear_status(
        &mut self,
        node: NodeLease,
    ) -> wasmtime::Result<Result<(), PluginError>> {
        let call = self.require_call()?;
        if call.purpose() != CallPurpose::NodeAction {
            return Ok(Err(permission_denied()));
        }
        let binding = match self.meta.scope.resolve_node(&node) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        if !self.status_allowed(&binding) {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        Ok(services.clear_node_status(&call, &binding).await)
    }

    async fn host_http_send(
        &mut self,
        request: PluginHttpRequest,
    ) -> wasmtime::Result<Result<PluginHttpResponse, PluginError>> {
        let call = self.require_call()?;
        if call.purpose() == CallPurpose::Activate {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        Ok(services.http_send(&call, request).await)
    }

    async fn host_browser_open_tab(
        &mut self,
        url: String,
    ) -> wasmtime::Result<Result<TabLease, PluginError>> {
        let call = match self.require_browser_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        if call.purpose() != CallPurpose::NodeAction {
            return Ok(Err(permission_denied()));
        }
        let services = self.meta.services.clone();
        let binding = match services.browser_open_tab(&call, url).await {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        match self.meta.scope.issue_tab(binding.clone()) {
            Ok(lease) => Ok(Ok(lease)),
            Err(error) => {
                if services.browser_close_tab(&call, &binding).await.is_err() {
                    logging::debug!("failed to close an untracked browser tab");
                }
                Ok(Err(error))
            }
        }
    }

    async fn host_browser_close_tab(
        &mut self,
        tab: TabLease,
    ) -> wasmtime::Result<Result<(), PluginError>> {
        let call = match self.require_browser_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        let binding = match self.meta.scope.resolve_tab(&tab) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        let services = self.meta.services.clone();
        let result = services.browser_close_tab(&call, &binding).await;
        if result.is_ok() {
            self.meta.scope.revoke_tab(&tab);
        }
        Ok(result)
    }

    async fn host_browser_query_state(
        &mut self,
        tab: TabLease,
    ) -> wasmtime::Result<Result<BrowserPageState, PluginError>> {
        let call = match self.require_browser_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        let binding = match self.meta.scope.resolve_tab(&tab) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        let services = self.meta.services.clone();
        Ok(services.browser_query_state(&call, &binding).await)
    }

    async fn host_browser_element_present(
        &mut self,
        tab: TabLease,
        selector: String,
    ) -> wasmtime::Result<Result<bool, PluginError>> {
        let call = match self.require_browser_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        let binding = match self.meta.scope.resolve_tab(&tab) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        let services = self.meta.services.clone();
        Ok(services
            .browser_element_present(&call, &binding, selector)
            .await)
    }

    async fn host_browser_fill_text(
        &mut self,
        tab: TabLease,
        selector: String,
        value: String,
    ) -> wasmtime::Result<Result<(), PluginError>> {
        let call = match self.require_browser_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        let binding = match self.meta.scope.resolve_tab(&tab) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        let services = self.meta.services.clone();
        Ok(services
            .browser_fill_text(&call, &binding, selector, value)
            .await)
    }

    async fn host_browser_attach_files(
        &mut self,
        tab: TabLease,
        selector: String,
        files: Vec<MediaHandle>,
    ) -> wasmtime::Result<Result<(), PluginError>> {
        let call = match self.require_browser_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        if !self.meta.scope.grants().browser_attach() {
            return Ok(Err(permission_denied()));
        }
        let tab_binding = match self.meta.scope.resolve_tab(&tab) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        let mut resolved_files = Vec::with_capacity(files.len());
        for handle in files {
            match self.meta.scope.resolve_media(&handle) {
                Ok(binding) => resolved_files.push(binding),
                Err(error) => return Ok(Err(error)),
            }
        }
        let services = self.meta.services.clone();
        Ok(services
            .browser_attach_files(&call, &tab_binding, selector, resolved_files)
            .await)
    }

    async fn host_browser_arm_capture(
        &mut self,
        tab: TabLease,
        node: NodeLease,
    ) -> wasmtime::Result<Result<CaptureLease, PluginError>> {
        let call = match self.require_browser_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        if call.purpose() != CallPurpose::NodeAction {
            return Ok(Err(permission_denied()));
        }
        if !self.meta.scope.grants().browser_capture() {
            return Ok(Err(permission_denied()));
        }
        let tab_binding = match self.meta.scope.resolve_tab(&tab) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        let node_binding = match self.meta.scope.resolve_node(&node) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        let services = self.meta.services.clone();
        let capture = match services
            .browser_arm_capture(&call, &tab_binding, &node_binding)
            .await
        {
            Ok(capture) => capture,
            Err(error) => return Ok(Err(error)),
        };
        match self.meta.scope.issue_capture(capture.clone()) {
            Ok(lease) => Ok(Ok(lease)),
            Err(error) => {
                if services
                    .browser_disarm_capture(&call, &capture)
                    .await
                    .is_err()
                {
                    logging::debug!("failed to disarm an untracked browser capture");
                }
                Ok(Err(error))
            }
        }
    }

    async fn host_browser_disarm_capture(
        &mut self,
        capture: CaptureLease,
    ) -> wasmtime::Result<Result<(), PluginError>> {
        let call = match self.require_browser_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        let binding = match self.meta.scope.resolve_capture(&capture) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        self.meta.scope.revoke_capture(&capture);
        let services = self.meta.services.clone();
        Ok(services.browser_disarm_capture(&call, &binding).await)
    }

    async fn host_browser_adopt_download(
        &mut self,
        capture: CaptureLease,
        download: DownloadHandle,
    ) -> wasmtime::Result<Result<(), PluginError>> {
        let call = match self.require_browser_call()? {
            Ok(call) => call,
            Err(error) => return Ok(Err(error)),
        };
        if !self.meta.scope.grants().browser_capture() {
            return Ok(Err(permission_denied()));
        }
        let capture_binding = match self.meta.scope.resolve_capture(&capture) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        let download_binding = match self.meta.scope.resolve_download(&download) {
            Ok(binding) => binding,
            Err(error) => return Ok(Err(error)),
        };
        if download_binding.capture_id() != capture_binding.capture_id() {
            return Ok(Err(stale_handle()));
        }
        let services = self.meta.services.clone();
        let result = services
            .browser_adopt_download(&call, &capture_binding, &download_binding)
            .await;
        if result.is_ok() {
            self.meta.scope.revoke_capture(&capture);
            self.meta.scope.revoke_download(&download);
        }
        Ok(result)
    }

    fn status_allowed(&self, binding: &NodeBinding) -> bool {
        let Some(action_id) = binding.action_id() else {
            return false;
        };
        let Some(contribution) = self
            .meta
            .manifest
            .contributions()
            .node_actions()
            .iter()
            .find(|contribution| contribution.id() == action_id)
        else {
            return false;
        };
        contribution.node_types().contains(&binding.media_type())
            && self
                .meta
                .scope
                .grants()
                .allows_node_status(binding.media_type())
    }
}

struct GuestNodeInput {
    prompt: String,
    references: Vec<GuestReference>,
}

struct GuestReference {
    role: String,
    token: String,
    media_type: PluginMediaType,
}

trait HostFailure: Sized {
    fn from_plugin(meta: &PluginMeta, error: PluginError) -> Self;
}

impl HostFailure for interactive_abi::openflow::plugin::types::Failure {
    fn from_plugin(meta: &PluginMeta, error: PluginError) -> Self {
        Self {
            code: error.code().as_str().to_owned(),
            detail_key: permitted_detail(meta, &error),
        }
    }
}

impl HostFailure for media_abi::openflow::plugin::types::Failure {
    fn from_plugin(meta: &PluginMeta, error: PluginError) -> Self {
        Self {
            code: error.code().as_str().to_owned(),
            detail_key: permitted_detail(meta, &error),
        }
    }
}

impl HostFailure for browser_abi::openflow::plugin::types::Failure {
    fn from_plugin(meta: &PluginMeta, error: PluginError) -> Self {
        Self {
            code: error.code().as_str().to_owned(),
            detail_key: permitted_detail(meta, &error),
        }
    }
}

fn permitted_detail(meta: &PluginMeta, error: &PluginError) -> Option<String> {
    let detail_key = error.detail_key()?;
    if meta.localization.translate("en", detail_key).is_some() {
        Some(detail_key.to_owned())
    } else {
        None
    }
}

macro_rules! impl_host_core {
    ($abi:ident) => {
        impl $abi::openflow::plugin::host_core::Host for StoreData {
            async fn get_config(
                &mut self,
            ) -> wasmtime::Result<
                Result<
                    $abi::openflow::plugin::types::Config,
                    $abi::openflow::plugin::types::Failure,
                >,
            > {
                match self.host_get_config().await {
                    Ok(Ok(config)) => Ok(Ok($abi::openflow::plugin::types::Config {
                        revision: config.revision().to_owned(),
                        json: config.json().to_owned(),
                    })),
                    Ok(Err(error)) => Ok(Err(
                        <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                            self.meta.as_ref(),
                            error,
                        ),
                    )),
                    Err(error) => Err(error),
                }
            }

            async fn set_config(
                &mut self,
                expected_revision: String,
                json: String,
            ) -> wasmtime::Result<
                Result<
                    $abi::openflow::plugin::types::Config,
                    $abi::openflow::plugin::types::Failure,
                >,
            > {
                match self.host_set_config(expected_revision, json).await {
                    Ok(Ok(config)) => Ok(Ok($abi::openflow::plugin::types::Config {
                        revision: config.revision().to_owned(),
                        json: config.json().to_owned(),
                    })),
                    Ok(Err(error)) => Ok(Err(
                        <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                            self.meta.as_ref(),
                            error,
                        ),
                    )),
                    Err(error) => Err(error),
                }
            }
        }

        impl $abi::openflow::plugin::types::Host for StoreData {}
    };
}

impl_host_core!(interactive_abi);
impl_host_core!(media_abi);
impl_host_core!(browser_abi);

macro_rules! impl_host_http {
    ($abi:ident) => {
        impl $abi::openflow::plugin::host_http::Host for StoreData {
            async fn send(
                &mut self,
                value: $abi::openflow::plugin::host_http::Request,
            ) -> wasmtime::Result<
                Result<
                    $abi::openflow::plugin::host_http::Response,
                    $abi::openflow::plugin::types::Failure,
                >,
            > {
                let method = match value.method {
                    $abi::openflow::plugin::host_http::Method::Get => PluginHttpMethod::Get,
                    $abi::openflow::plugin::host_http::Method::Post => PluginHttpMethod::Post,
                    $abi::openflow::plugin::host_http::Method::Put => PluginHttpMethod::Put,
                    $abi::openflow::plugin::host_http::Method::Patch => PluginHttpMethod::Patch,
                    $abi::openflow::plugin::host_http::Method::Delete => PluginHttpMethod::Delete,
                };
                let mut request = PluginHttpRequest::new(method, value.url);
                for header in value.headers {
                    match request.with_header(&header.name, &header.value) {
                        Ok(next) => request = next,
                        Err(error) => {
                            return Ok(Err(
                                <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                                    self.meta.as_ref(),
                                    error,
                                ),
                            ));
                        }
                    }
                }
                match value.body {
                    $abi::openflow::plugin::host_http::Body::Empty => {}
                    $abi::openflow::plugin::host_http::Body::Bytes(bytes) => {
                        request = request.with_body(bytes);
                    }
                    $abi::openflow::plugin::host_http::Body::Multipart(_) => {
                        return Ok(Err(
                            <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                                self.meta.as_ref(),
                                capability_unavailable(),
                            ),
                        ));
                    }
                }
                request = request.with_bound_auth(value.use_bound_auth);
                match self.host_http_send(request).await {
                    Ok(Ok(response)) => Ok(Ok($abi::openflow::plugin::host_http::Response {
                        status: response.status(),
                        headers: response
                            .headers()
                            .iter()
                            .map(|(name, value)| {
                                $abi::openflow::plugin::host_http::Header {
                                    name: name.clone(),
                                    value: value.clone(),
                                }
                            })
                            .collect(),
                        body: response.body().to_vec(),
                    })),
                    Ok(Err(error)) => Ok(Err(
                        <$abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                            self.meta.as_ref(),
                            error,
                        ),
                    )),
                    Err(error) => Err(error),
                }
            }
        }
    };
}

impl_host_http!(interactive_abi);
impl_host_http!(media_abi);
impl_host_http!(browser_abi);

impl browser_abi::openflow::plugin::host_node::Host for StoreData {
    async fn read_input(
        &mut self,
        node: browser_abi::openflow::plugin::types::NodeLease,
    ) -> wasmtime::Result<
        Result<
            browser_abi::openflow::plugin::types::NodeInput,
            browser_abi::openflow::plugin::types::Failure,
        >,
    > {
        match self.host_read_input(NodeLease::new(node.token)).await {
            Ok(Ok(input)) => Ok(Ok(browser_abi::openflow::plugin::types::NodeInput {
                prompt: input.prompt,
                references: input
                    .references
                    .into_iter()
                    .map(
                        |reference| browser_abi::openflow::plugin::types::Reference {
                            role: reference.role,
                            media: browser_abi::openflow::plugin::types::MediaHandle {
                                token: reference.token,
                            },
                            media_type: browser_media_type(reference.media_type),
                        },
                    )
                    .collect(),
            })),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn set_status(
        &mut self,
        node: browser_abi::openflow::plugin::types::NodeLease,
        label_key: String,
        cancellable: bool,
    ) -> wasmtime::Result<Result<(), browser_abi::openflow::plugin::types::Failure>> {
        match self
            .host_set_status(NodeLease::new(node.token), label_key, cancellable)
            .await
        {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn clear_status(
        &mut self,
        node: browser_abi::openflow::plugin::types::NodeLease,
    ) -> wasmtime::Result<Result<(), browser_abi::openflow::plugin::types::Failure>> {
        match self.host_clear_status(NodeLease::new(node.token)).await {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }
}

impl browser_abi::openflow::plugin::host_browser::Host for StoreData {
    async fn open_tab(
        &mut self,
        url: String,
    ) -> wasmtime::Result<
        Result<
            browser_abi::openflow::plugin::types::TabLease,
            browser_abi::openflow::plugin::types::Failure,
        >,
    > {
        match self.host_browser_open_tab(url).await {
            Ok(Ok(lease)) => Ok(Ok(browser_abi::openflow::plugin::types::TabLease {
                token: lease.token().to_owned(),
            })),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn close_tab(
        &mut self,
        tab: browser_abi::openflow::plugin::types::TabLease,
    ) -> wasmtime::Result<Result<(), browser_abi::openflow::plugin::types::Failure>> {
        match self.host_browser_close_tab(TabLease::new(tab.token)).await {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn query_state(
        &mut self,
        tab: browser_abi::openflow::plugin::types::TabLease,
    ) -> wasmtime::Result<
        Result<
            browser_abi::openflow::plugin::host_browser::PageState,
            browser_abi::openflow::plugin::types::Failure,
        >,
    > {
        match self
            .host_browser_query_state(TabLease::new(tab.token))
            .await
        {
            Ok(Ok(state)) => {
                let mapped = match state {
                    BrowserPageState::Ready => {
                        browser_abi::openflow::plugin::host_browser::PageState::Ready
                    }
                    BrowserPageState::SignIn => {
                        browser_abi::openflow::plugin::host_browser::PageState::SignIn
                    }
                    BrowserPageState::Unavailable => {
                        browser_abi::openflow::plugin::host_browser::PageState::Unavailable
                    }
                };
                Ok(Ok(mapped))
            }
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn element_present(
        &mut self,
        tab: browser_abi::openflow::plugin::types::TabLease,
        selector: String,
    ) -> wasmtime::Result<Result<bool, browser_abi::openflow::plugin::types::Failure>> {
        match self
            .host_browser_element_present(TabLease::new(tab.token), selector)
            .await
        {
            Ok(Ok(present)) => Ok(Ok(present)),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn fill_text(
        &mut self,
        tab: browser_abi::openflow::plugin::types::TabLease,
        selector: String,
        value: String,
    ) -> wasmtime::Result<Result<(), browser_abi::openflow::plugin::types::Failure>> {
        match self
            .host_browser_fill_text(TabLease::new(tab.token), selector, value)
            .await
        {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn attach_files(
        &mut self,
        tab: browser_abi::openflow::plugin::types::TabLease,
        selector: String,
        files: Vec<browser_abi::openflow::plugin::types::MediaHandle>,
    ) -> wasmtime::Result<Result<(), browser_abi::openflow::plugin::types::Failure>> {
        let handles = files
            .into_iter()
            .map(|handle| MediaHandle::new(handle.token))
            .collect();
        match self
            .host_browser_attach_files(TabLease::new(tab.token), selector, handles)
            .await
        {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn arm_capture(
        &mut self,
        tab: browser_abi::openflow::plugin::types::TabLease,
        node: browser_abi::openflow::plugin::types::NodeLease,
    ) -> wasmtime::Result<
        Result<
            browser_abi::openflow::plugin::types::CaptureLease,
            browser_abi::openflow::plugin::types::Failure,
        >,
    > {
        match self
            .host_browser_arm_capture(TabLease::new(tab.token), NodeLease::new(node.token))
            .await
        {
            Ok(Ok(lease)) => Ok(Ok(browser_abi::openflow::plugin::types::CaptureLease {
                token: lease.token().to_owned(),
            })),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn disarm_capture(
        &mut self,
        capture: browser_abi::openflow::plugin::types::CaptureLease,
    ) -> wasmtime::Result<Result<(), browser_abi::openflow::plugin::types::Failure>> {
        match self
            .host_browser_disarm_capture(CaptureLease::new(capture.token))
            .await
        {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn adopt_download(
        &mut self,
        capture: browser_abi::openflow::plugin::types::CaptureLease,
        download: browser_abi::openflow::plugin::types::DownloadHandle,
    ) -> wasmtime::Result<Result<(), browser_abi::openflow::plugin::types::Failure>> {
        match self
            .host_browser_adopt_download(
                CaptureLease::new(capture.token),
                DownloadHandle::new(download.token),
            )
            .await
        {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <browser_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }
}

impl interactive_abi::openflow::plugin::host_node::Host for StoreData {
    async fn read_input(
        &mut self,
        node: interactive_abi::openflow::plugin::types::NodeLease,
    ) -> wasmtime::Result<
        Result<
            interactive_abi::openflow::plugin::types::NodeInput,
            interactive_abi::openflow::plugin::types::Failure,
        >,
    > {
        match self.host_read_input(NodeLease::new(node.token)).await {
            Ok(Ok(input)) => Ok(Ok(interactive_abi::openflow::plugin::types::NodeInput {
                prompt: input.prompt,
                references: input
                    .references
                    .into_iter()
                    .map(
                        |reference| interactive_abi::openflow::plugin::types::Reference {
                            role: reference.role,
                            media: interactive_abi::openflow::plugin::types::MediaHandle {
                                token: reference.token,
                            },
                            media_type: interactive_media_type(reference.media_type),
                        },
                    )
                    .collect(),
            })),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn set_status(
        &mut self,
        node: interactive_abi::openflow::plugin::types::NodeLease,
        label_key: String,
        cancellable: bool,
    ) -> wasmtime::Result<Result<(), interactive_abi::openflow::plugin::types::Failure>> {
        match self
            .host_set_status(NodeLease::new(node.token), label_key, cancellable)
            .await
        {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }

    async fn clear_status(
        &mut self,
        node: interactive_abi::openflow::plugin::types::NodeLease,
    ) -> wasmtime::Result<Result<(), interactive_abi::openflow::plugin::types::Failure>> {
        match self.host_clear_status(NodeLease::new(node.token)).await {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(error)) => Ok(Err(
                <interactive_abi::openflow::plugin::types::Failure as HostFailure>::from_plugin(
                    self.meta.as_ref(),
                    error,
                ),
            )),
            Err(error) => Err(error),
        }
    }
}

struct MemoryLimiter {
    max_memory_bytes: usize,
    total_bytes: usize,
    exceeded: Arc<AtomicBool>,
}

impl MemoryLimiter {
    fn new(max_memory_bytes: usize) -> Self {
        Self {
            max_memory_bytes,
            total_bytes: 0,
            exceeded: Arc::new(AtomicBool::new(false)),
        }
    }

    fn exceeded(&self) -> bool {
        self.exceeded.load(Ordering::Relaxed)
    }
}

impl ResourceLimiter for MemoryLimiter {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let total = self
            .total_bytes
            .saturating_sub(current)
            .saturating_add(desired);
        if desired > self.max_memory_bytes || total > self.max_memory_bytes {
            self.exceeded.store(true, Ordering::Relaxed);
            return Ok(false);
        }
        self.total_bytes = total;
        Ok(true)
    }

    fn memory_grow_failed(&mut self, _error: wasmtime::Error) -> wasmtime::Result<()> {
        self.exceeded.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > MAX_TABLE_ELEMENTS {
            self.exceeded.store(true, Ordering::Relaxed);
            return Ok(false);
        }
        Ok(true)
    }

    fn table_grow_failed(&mut self, _error: wasmtime::Error) -> wasmtime::Result<()> {
        self.exceeded.store(true, Ordering::Relaxed);
        Ok(())
    }
}

struct EpochTicker {
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

impl EpochTicker {
    fn spawn(engine: &Engine, runtime: &tokio::runtime::Handle, tick: Duration) -> Self {
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let engine = engine.clone();
        let task = runtime.spawn(async move {
            let mut interval = tokio::time::interval(tick);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    () = token.cancelled() => break,
                    _ = interval.tick() => engine.increment_epoch(),
                }
            }
        });
        Self { cancel, task }
    }
}

impl Drop for EpochTicker {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.task.abort();
    }
}

fn interactive_failure(failure: interactive_abi::openflow::plugin::types::Failure) -> GuestFailure {
    GuestFailure {
        code: failure.code,
        detail_key: failure.detail_key,
    }
}

fn media_failure(failure: media_abi::openflow::plugin::types::Failure) -> GuestFailure {
    GuestFailure {
        code: failure.code,
        detail_key: failure.detail_key,
    }
}

fn guest_failure(meta: &PluginMeta, failure: GuestFailure) -> PluginError {
    let code = PluginErrorCode::from_stable_str(&failure.code)
        .or_else(|| PluginErrorCode::from_stable_str(&format!("plugins.{}", failure.code)))
        .unwrap_or(PluginErrorCode::Trap);
    let mut error = PluginError::new(code);
    if let Some(detail_key) = failure.detail_key {
        let permitted = meta.localization.translate("en", &detail_key).is_some();
        if permitted {
            error = error.with_detail_key(detail_key);
        }
    }
    error
}

fn classify_call_error(error: &wasmtime::Error, call: &CallContext, exceeded: bool) -> PluginError {
    if exceeded {
        return resource_limit();
    }
    if let Some(trap) = error.downcast_ref::<Trap>() {
        return match trap {
            Trap::OutOfFuel => resource_limit(),
            Trap::Interrupt => {
                if call.cancellation().is_cancelled() {
                    cancelled_error()
                } else if Instant::now() >= call.deadline() {
                    timeout_error()
                } else {
                    trap_error()
                }
            }
            _ => trap_error(),
        };
    }
    trap_error()
}

fn serialize_ui_event(event: &UiEvent) -> Result<String, PluginError> {
    let value = match event.value() {
        UiEventValue::Null => serde_json::Value::Null,
        UiEventValue::Bool(value) => serde_json::Value::Bool(*value),
        UiEventValue::Text(value) => serde_json::Value::String(value.clone()),
    };
    let kind = match event.kind() {
        UiEventKind::Click => "click",
        UiEventKind::Commit => "commit",
    };
    serde_json::to_string(&serde_json::json!({
        "revision": event.revision(),
        "id": event.id().as_str(),
        "kind": kind,
        "value": value,
    }))
    .map_err(|_| PluginError::new(PluginErrorCode::InvalidUi))
}

fn interactive_media_type(
    media_type: PluginMediaType,
) -> interactive_abi::openflow::plugin::types::MediaType {
    match media_type {
        PluginMediaType::Image => interactive_abi::openflow::plugin::types::MediaType::Image,
        PluginMediaType::Video => interactive_abi::openflow::plugin::types::MediaType::Video,
        PluginMediaType::Audio => interactive_abi::openflow::plugin::types::MediaType::Audio,
    }
}

fn media_media_type(media_type: PluginMediaType) -> media_abi::openflow::plugin::types::MediaType {
    match media_type {
        PluginMediaType::Image => media_abi::openflow::plugin::types::MediaType::Image,
        PluginMediaType::Video => media_abi::openflow::plugin::types::MediaType::Video,
        PluginMediaType::Audio => media_abi::openflow::plugin::types::MediaType::Audio,
    }
}

fn media_media_type_from_wit(
    media_type: media_abi::openflow::plugin::types::MediaType,
) -> PluginMediaType {
    match media_type {
        media_abi::openflow::plugin::types::MediaType::Image => PluginMediaType::Image,
        media_abi::openflow::plugin::types::MediaType::Video => PluginMediaType::Video,
        media_abi::openflow::plugin::types::MediaType::Audio => PluginMediaType::Audio,
    }
}

fn interactive_host_event(event: HostEvent) -> interactive_abi::openflow::plugin::types::HostEvent {
    match event {
        HostEvent::NodeCancelled(lease) => {
            interactive_abi::openflow::plugin::types::HostEvent::NodeCancelled(
                interactive_abi::openflow::plugin::types::NodeLease {
                    token: lease.token().to_owned(),
                },
            )
        }
        HostEvent::DownloadCompleted(download) => {
            interactive_abi::openflow::plugin::types::HostEvent::DownloadCompleted(
                interactive_abi::openflow::plugin::types::DownloadReady {
                    capture: interactive_abi::openflow::plugin::types::CaptureLease {
                        token: download.capture().token().to_owned(),
                    },
                    download: interactive_abi::openflow::plugin::types::DownloadHandle {
                        token: download.download().token().to_owned(),
                    },
                    media_type: interactive_media_type(download.media_type()),
                    size_bytes: download.size_bytes(),
                },
            )
        }
        HostEvent::BrowserClosed => {
            interactive_abi::openflow::plugin::types::HostEvent::BrowserClosed
        }
    }
}

fn media_host_event(event: HostEvent) -> media_abi::openflow::plugin::types::HostEvent {
    match event {
        HostEvent::NodeCancelled(lease) => {
            media_abi::openflow::plugin::types::HostEvent::NodeCancelled(
                media_abi::openflow::plugin::types::NodeLease {
                    token: lease.token().to_owned(),
                },
            )
        }
        HostEvent::DownloadCompleted(download) => {
            media_abi::openflow::plugin::types::HostEvent::DownloadCompleted(
                media_abi::openflow::plugin::types::DownloadReady {
                    capture: media_abi::openflow::plugin::types::CaptureLease {
                        token: download.capture().token().to_owned(),
                    },
                    download: media_abi::openflow::plugin::types::DownloadHandle {
                        token: download.download().token().to_owned(),
                    },
                    media_type: media_media_type(download.media_type()),
                    size_bytes: download.size_bytes(),
                },
            )
        }
        HostEvent::BrowserClosed => media_abi::openflow::plugin::types::HostEvent::BrowserClosed,
    }
}

fn browser_failure(failure: browser_abi::openflow::plugin::types::Failure) -> GuestFailure {
    GuestFailure {
        code: failure.code,
        detail_key: failure.detail_key,
    }
}

fn browser_media_type(
    media_type: PluginMediaType,
) -> browser_abi::openflow::plugin::types::MediaType {
    match media_type {
        PluginMediaType::Image => browser_abi::openflow::plugin::types::MediaType::Image,
        PluginMediaType::Video => browser_abi::openflow::plugin::types::MediaType::Video,
        PluginMediaType::Audio => browser_abi::openflow::plugin::types::MediaType::Audio,
    }
}

fn browser_host_event(event: HostEvent) -> browser_abi::openflow::plugin::types::HostEvent {
    match event {
        HostEvent::NodeCancelled(lease) => {
            browser_abi::openflow::plugin::types::HostEvent::NodeCancelled(
                browser_abi::openflow::plugin::types::NodeLease {
                    token: lease.token().to_owned(),
                },
            )
        }
        HostEvent::DownloadCompleted(download) => {
            browser_abi::openflow::plugin::types::HostEvent::DownloadCompleted(
                browser_abi::openflow::plugin::types::DownloadReady {
                    capture: browser_abi::openflow::plugin::types::CaptureLease {
                        token: download.capture().token().to_owned(),
                    },
                    download: browser_abi::openflow::plugin::types::DownloadHandle {
                        token: download.download().token().to_owned(),
                    },
                    media_type: browser_media_type(download.media_type()),
                    size_bytes: download.size_bytes(),
                },
            )
        }
        HostEvent::BrowserClosed => browser_abi::openflow::plugin::types::HostEvent::BrowserClosed,
    }
}

fn provider_catalog(
    catalog: media_abi::exports::openflow::plugin::guest_media_provider::Catalog,
) -> ProviderCatalog {
    let mappings = catalog
        .legacy_mappings
        .into_iter()
        .map(|mapping| {
            let mut mapped = LegacyMapping::new(mapping.format_id, mapping.media_type_key);
            if let Some(key) = mapping.remote_id_key {
                mapped = mapped.with_remote_id_key(key);
            }
            if let Some(key) = mapping.model_key {
                mapped = mapped.with_model_key(key);
            }
            mapped
        })
        .collect();
    ProviderCatalog::new(
        catalog.descriptor_json,
        catalog.model_schemas_json,
        mappings,
    )
}

fn media_task_data(
    task: ProviderTaskData,
) -> media_abi::exports::openflow::plugin::guest_media_provider::TaskData {
    media_abi::exports::openflow::plugin::guest_media_provider::TaskData {
        remote_id: task.remote_id,
        extra_json: task.extra_json,
    }
}

fn provider_submission(
    submission: media_abi::exports::openflow::plugin::guest_media_provider::Submission,
) -> ProviderSubmission {
    match submission {
        media_abi::exports::openflow::plugin::guest_media_provider::Submission::Pending(task) => {
            ProviderSubmission::Pending(ProviderTaskData::new(task.remote_id, task.extra_json))
        }
        media_abi::exports::openflow::plugin::guest_media_provider::Submission::Completed(
            artifacts,
        ) => ProviderSubmission::Completed(artifacts.into_iter().map(provider_artifact).collect()),
    }
}

fn provider_artifact(
    artifact: media_abi::exports::openflow::plugin::guest_media_provider::Artifact,
) -> ProviderArtifact {
    match artifact {
        media_abi::exports::openflow::plugin::guest_media_provider::Artifact::Remote(remote) => {
            ProviderArtifact::Remote {
                url: remote.url,
                expires_at_unix_ms: remote.expires_at_unix_ms,
            }
        }
        media_abi::exports::openflow::plugin::guest_media_provider::Artifact::Inline(inline) => {
            ProviderArtifact::Inline {
                media_type: media_media_type_from_wit(inline.media_type),
                bytes: inline.bytes,
            }
        }
    }
}

fn provider_poll(
    poll: media_abi::exports::openflow::plugin::guest_media_provider::Poll,
) -> ProviderPoll {
    match poll {
        media_abi::exports::openflow::plugin::guest_media_provider::Poll::Waiting(progress) => {
            ProviderPoll::Waiting(progress)
        }
        media_abi::exports::openflow::plugin::guest_media_provider::Poll::Completed(artifacts) => {
            ProviderPoll::Completed(artifacts.into_iter().map(provider_artifact).collect())
        }
        media_abi::exports::openflow::plugin::guest_media_provider::Poll::Failed => {
            ProviderPoll::Failed
        }
        media_abi::exports::openflow::plugin::guest_media_provider::Poll::Cancelled => {
            ProviderPoll::Cancelled
        }
    }
}

fn provider_cancel_outcome(
    outcome: media_abi::exports::openflow::plugin::guest_media_provider::CancelOutcome,
) -> ProviderCancelOutcome {
    match outcome {
        media_abi::exports::openflow::plugin::guest_media_provider::CancelOutcome::Cancelled => {
            ProviderCancelOutcome::Cancelled
        }
        media_abi::exports::openflow::plugin::guest_media_provider::CancelOutcome::AlreadyFinished => {
            ProviderCancelOutcome::AlreadyFinished
        }
        media_abi::exports::openflow::plugin::guest_media_provider::CancelOutcome::Unsupported => {
            ProviderCancelOutcome::Unsupported
        }
        media_abi::exports::openflow::plugin::guest_media_provider::CancelOutcome::Unconfirmed => {
            ProviderCancelOutcome::Unconfirmed
        }
    }
}

fn capability_unavailable() -> PluginError {
    PluginError::new(PluginErrorCode::CapabilityUnavailable)
}

fn incompatible_version() -> PluginError {
    PluginError::new(PluginErrorCode::IncompatibleVersion)
}

fn invalid_package() -> PluginError {
    PluginError::new(PluginErrorCode::InvalidPackage)
}

fn permission_denied() -> PluginError {
    PluginError::new(PluginErrorCode::PermissionDenied)
}

fn resource_limit() -> PluginError {
    PluginError::new(PluginErrorCode::ResourceLimit)
}

fn trap_error() -> PluginError {
    PluginError::new(PluginErrorCode::Trap)
}

fn timeout_error() -> PluginError {
    PluginError::new(PluginErrorCode::Timeout)
}

fn cancelled_error() -> PluginError {
    PluginError::new(PluginErrorCode::Cancelled)
}

fn stale_handle() -> PluginError {
    PluginError::new(PluginErrorCode::StaleHandle)
}
