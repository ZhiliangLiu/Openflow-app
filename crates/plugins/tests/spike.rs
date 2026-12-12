use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use plugins::spike::node_action_bindings::openflow::plugin::types::{
    ActionInput, Failure as NodeFailure, MediaType, NodeInput, NodeLease,
};
use plugins::spike::node_action_bindings::{NodeActionPlugin, openflow as node_action_wit};
use plugins::spike::settings_bindings::openflow::plugin::host_core::Host as SettingsHostCore;
use plugins::spike::settings_bindings::openflow::plugin::types::{
    Config, Failure as SettingsFailure,
};
use plugins::spike::settings_bindings::{SettingsPagePlugin, openflow as settings_wit};
use plugins::spike::{FUEL_PER_CALL, PAGE_SIZE, engine, fixture_bindings};
use wasmtime::component::{Component, HasSelf, Linker};
use wasmtime::{Engine, Store, Trap};

struct SettingsHost {
    config: Config,
    failure: Option<String>,
    limits: plugins::spike::MemoryLimiter,
}

impl SettingsHost {
    fn new(json: &str) -> Self {
        Self {
            config: Config {
                revision: "1".to_string(),
                json: json.to_string(),
            },
            failure: None,
            limits: plugins::spike::MemoryLimiter::new(64 * PAGE_SIZE, 1024),
        }
    }

    fn failing(code: &str) -> Self {
        Self {
            failure: Some(code.to_string()),
            ..Self::new("{}")
        }
    }
}

impl settings_wit::plugin::types::Host for SettingsHost {}

impl SettingsHostCore for SettingsHost {
    async fn get_config(&mut self) -> wasmtime::Result<Result<Config, SettingsFailure>> {
        if let Some(code) = &self.failure {
            return Ok(Err(SettingsFailure {
                code: code.clone(),
                detail_key: None,
            }));
        }
        Ok(Ok(self.config.clone()))
    }

    async fn set_config(
        &mut self,
        expected_revision: String,
        json: String,
    ) -> wasmtime::Result<Result<Config, SettingsFailure>> {
        if expected_revision != self.config.revision {
            return Ok(Err(SettingsFailure {
                code: "config_conflict".to_string(),
                detail_key: None,
            }));
        }
        self.config.json = json;
        Ok(Ok(self.config.clone()))
    }
}

struct NodeActionHost {
    limits: plugins::spike::MemoryLimiter,
    statuses: Vec<(String, String, bool)>,
}

impl NodeActionHost {
    fn new() -> Self {
        Self {
            limits: plugins::spike::MemoryLimiter::new(64 * PAGE_SIZE, 1024),
            statuses: Vec::new(),
        }
    }
}

impl node_action_wit::plugin::types::Host for NodeActionHost {}

impl node_action_wit::plugin::host_node::Host for NodeActionHost {
    async fn read_input(
        &mut self,
        _node: NodeLease,
    ) -> wasmtime::Result<Result<NodeInput, NodeFailure>> {
        Ok(Ok(NodeInput {
            prompt: "draw a cat".to_string(),
            references: Vec::new(),
        }))
    }

    async fn set_status(
        &mut self,
        node: NodeLease,
        label_key: String,
        cancellable: bool,
    ) -> wasmtime::Result<Result<(), NodeFailure>> {
        self.statuses.push((node.token, label_key, cancellable));
        Ok(Ok(()))
    }

    async fn clear_status(
        &mut self,
        _node: NodeLease,
    ) -> wasmtime::Result<Result<(), NodeFailure>> {
        Ok(Ok(()))
    }
}

struct FixtureHost {
    limits: plugins::spike::MemoryLimiter,
}

impl FixtureHost {
    fn new(memory_pages: usize) -> Self {
        Self {
            limits: plugins::spike::MemoryLimiter::new(memory_pages * PAGE_SIZE, 1024),
        }
    }
}

fn run<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("build tokio runtime")
        .block_on(future)
}

fn wit_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("wit")
}

fn encode_component(engine: &Engine, world_name: &str, core_wat: &str) -> Component {
    let mut resolve = wit_parser::Resolve::new();
    let (package, _files) = resolve.push_path(wit_path()).expect("parse WIT package");
    let world = resolve
        .select_world(&[package], Some(world_name))
        .expect("select world");

    let mut module = wat::parse_str(core_wat).expect("parse core WAT");
    wit_component::embed_component_metadata(
        &mut module,
        &resolve,
        world,
        wit_component::StringEncoding::UTF8,
    )
    .expect("embed component metadata");
    let bytes = wit_component::ComponentEncoder::default()
        .module(&module)
        .expect("load core module")
        .validate(true)
        .encode()
        .expect("encode component");
    Component::new(engine, &bytes).expect("compile component")
}

fn settings_wat() -> &'static str {
    r#"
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
"#
}

fn node_action_wat() -> &'static str {
    r#"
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
"#
}

fn fixture_wat() -> &'static str {
    r#"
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
"#
}

#[test]
fn settings_world_calls_async_host_import_and_returns_json() {
    run(async {
        let engine = engine().expect("create engine");
        let component = encode_component(&engine, "settings-page-plugin", settings_wat());
        let json = r#"{"revision":"1","nodes":[]}"#;
        let mut store = Store::new(&engine, SettingsHost::new(json));
        store.limiter(|host| &mut host.limits);
        store.set_epoch_deadline(1_000_000);
        store.set_fuel(FUEL_PER_CALL).expect("set fuel");

        let mut linker = Linker::new(&engine);
        SettingsPagePlugin::add_to_linker::<SettingsHost, HasSelf<SettingsHost>>(
            &mut linker,
            |host| host,
        )
        .expect("register host imports");

        let bindings = SettingsPagePlugin::instantiate_async(&mut store, &component, &linker)
            .await
            .expect("instantiate settings component");

        bindings
            .openflow_plugin_guest_lifecycle()
            .call_activate(&mut store)
            .await
            .expect("call activate")
            .expect("guest activate failure");
        let rendered = bindings
            .openflow_plugin_guest_ui()
            .call_render_settings(&mut store)
            .await
            .expect("call render-settings")
            .expect("guest render failure");
        assert_eq!(rendered, json);

        let event = r#"{"revision":"2"}"#;
        let echoed = bindings
            .openflow_plugin_guest_ui()
            .call_on_settings_event(&mut store, event)
            .await
            .expect("call on-settings-event")
            .expect("guest event failure");
        assert_eq!(echoed, event);

        bindings
            .openflow_plugin_guest_lifecycle()
            .call_deactivate(&mut store)
            .await
            .expect("call deactivate");
    });
}

#[test]
fn host_import_failure_is_visible_to_the_guest() {
    run(async {
        let engine = engine().expect("create engine");
        let component = encode_component(&engine, "settings-page-plugin", settings_wat());
        let mut store = Store::new(&engine, SettingsHost::failing("permission_denied"));
        store.limiter(|host| &mut host.limits);
        store.set_epoch_deadline(1_000_000);
        store.set_fuel(FUEL_PER_CALL).expect("set fuel");

        let mut linker = Linker::new(&engine);
        SettingsPagePlugin::add_to_linker::<SettingsHost, HasSelf<SettingsHost>>(
            &mut linker,
            |host| host,
        )
        .expect("register host imports");

        let bindings = SettingsPagePlugin::instantiate_async(&mut store, &component, &linker)
            .await
            .expect("instantiate settings component");

        let failure = bindings
            .openflow_plugin_guest_ui()
            .call_render_settings(&mut store)
            .await
            .expect("call render-settings")
            .expect_err("guest must report the host failure");
        assert_eq!(failure.code, "permission_denied");
    });
}

#[test]
fn node_action_world_calls_async_host_import_and_invokes_action() {
    run(async {
        let engine = engine().expect("create engine");
        let component = encode_component(&engine, "node-action-plugin", node_action_wat());
        let mut store = Store::new(&engine, NodeActionHost::new());
        store.limiter(|host| &mut host.limits);
        store.set_epoch_deadline(1_000_000);
        store.set_fuel(FUEL_PER_CALL).expect("set fuel");

        let mut linker = Linker::new(&engine);
        NodeActionPlugin::add_to_linker::<NodeActionHost, HasSelf<NodeActionHost>>(
            &mut linker,
            |host| host,
        )
        .expect("register host imports");

        let bindings = NodeActionPlugin::instantiate_async(&mut store, &component, &linker)
            .await
            .expect("instantiate node action component");

        bindings
            .openflow_plugin_guest_lifecycle()
            .call_activate(&mut store)
            .await
            .expect("call activate")
            .expect("guest activate failure");
        let input = ActionInput {
            node: NodeLease {
                token: "node-1".to_string(),
            },
            media_type: MediaType::Image,
        };
        bindings
            .openflow_plugin_guest_node_actions()
            .call_invoke(&mut store, "open-image", &input)
            .await
            .expect("call invoke")
            .expect("guest invoke failure");

        assert_eq!(
            store.data().statuses,
            vec![("node-1".to_string(), "running".to_string(), true)]
        );

        bindings
            .openflow_plugin_guest_lifecycle()
            .call_deactivate(&mut store)
            .await
            .expect("call deactivate");
    });
}

#[test]
fn fixture_components_import_and_export_only_declared_interfaces() {
    let engine = engine().expect("create engine");
    let settings = encode_component(&engine, "settings-page-plugin", settings_wat());
    let settings_type = settings.component_type();
    let mut imports: Vec<_> = settings_type
        .imports(&engine)
        .map(|(name, _)| name.to_string())
        .collect();
    imports.sort();
    let mut exports: Vec<_> = settings_type
        .exports(&engine)
        .map(|(name, _)| name.to_string())
        .collect();
    exports.sort();
    assert_eq!(
        imports,
        vec![
            "openflow:plugin/host-core@1.0.0".to_string(),
            "openflow:plugin/types@1.0.0".to_string(),
        ]
    );
    assert_eq!(
        exports,
        vec![
            "openflow:plugin/guest-lifecycle@1.0.0".to_string(),
            "openflow:plugin/guest-ui@1.0.0".to_string(),
        ]
    );

    let node_action = encode_component(&engine, "node-action-plugin", node_action_wat());
    let node_action_type = node_action.component_type();
    let mut imports: Vec<_> = node_action_type
        .imports(&engine)
        .map(|(name, _)| name.to_string())
        .collect();
    imports.sort();
    assert_eq!(
        imports,
        vec![
            "openflow:plugin/host-node@1.0.0".to_string(),
            "openflow:plugin/types@1.0.0".to_string(),
        ]
    );
    let mut exports: Vec<_> = node_action_type
        .exports(&engine)
        .map(|(name, _)| name.to_string())
        .collect();
    exports.sort();
    assert_eq!(
        exports,
        vec![
            "openflow:plugin/guest-lifecycle@1.0.0".to_string(),
            "openflow:plugin/guest-node-actions@1.0.0".to_string(),
        ]
    );

    let fixture = encode_component(&engine, "spike-fixture-plugin", fixture_wat());
    let mut exports: Vec<_> = fixture
        .component_type()
        .exports(&engine)
        .map(|(name, _)| name.to_string())
        .collect();
    exports.sort();
    assert_eq!(
        exports,
        vec!["openflow:plugin/guest-fixture@1.0.0".to_string()]
    );
}

#[test]
fn unknown_import_is_rejected_by_the_linker() {
    run(async {
        let engine = engine().expect("create engine");
        let unknown = r#"
(component
  (import "example:unknown-host/api@9.9.9"
    (instance $unknown
      (export "secret" (func (result u32))))))
"#;
        let bytes = wat::parse_str(unknown).expect("parse unknown component");
        let component = Component::new(&engine, &bytes).expect("compile unknown component");

        let mut store = Store::new(&engine, SettingsHost::new("{}"));
        let mut linker = Linker::new(&engine);
        SettingsPagePlugin::add_to_linker::<SettingsHost, HasSelf<SettingsHost>>(
            &mut linker,
            |host| host,
        )
        .expect("register host imports");

        let error = linker
            .instantiate_async(&mut store, &component)
            .await
            .expect_err("unknown import must fail to link");
        assert!(
            error.to_string().contains("unknown-host"),
            "unexpected error: {error}"
        );
    });
}

#[test]
fn fuel_stops_an_infinite_loop() {
    run(async {
        let engine = engine().expect("create engine");
        let component = encode_component(&engine, "spike-fixture-plugin", fixture_wat());
        let mut store = Store::new(&engine, FixtureHost::new(64));
        store.limiter(|host| &mut host.limits);
        store.set_epoch_deadline(1_000_000);
        store.set_fuel(100_000).expect("set fuel");

        let linker = Linker::new(&engine);
        let bindings = fixture_bindings::SpikeFixturePlugin::instantiate_async(
            &mut store, &component, &linker,
        )
        .await
        .expect("instantiate fixture component");

        let error = bindings
            .openflow_plugin_guest_fixture()
            .call_spin(&mut store)
            .await
            .expect_err("spin must run out of fuel");
        assert_eq!(
            *error.downcast_ref::<Trap>().expect("trap error"),
            Trap::OutOfFuel
        );
    });
}

#[test]
fn epoch_interruption_stops_an_infinite_loop() {
    run(async {
        let engine = engine().expect("create engine");
        let component = encode_component(&engine, "spike-fixture-plugin", fixture_wat());
        let cancelled = Arc::new(AtomicBool::new(false));
        let mut store = Store::new(&engine, FixtureHost::new(64));
        store.limiter(|host| &mut host.limits);
        store.set_fuel(u64::MAX / 2).expect("set fuel");
        store.set_epoch_deadline(1);
        store.epoch_deadline_callback({
            let cancelled = cancelled.clone();
            move |_| {
                if cancelled.load(Ordering::SeqCst) {
                    Ok(wasmtime::UpdateDeadline::Interrupt)
                } else {
                    Ok(wasmtime::UpdateDeadline::Continue(1))
                }
            }
        });

        let linker = Linker::new(&engine);
        let bindings = fixture_bindings::SpikeFixturePlugin::instantiate_async(
            &mut store, &component, &linker,
        )
        .await
        .expect("instantiate fixture component");

        let ticker_engine = engine.clone();
        let ticker = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            cancelled.store(true, Ordering::SeqCst);
            ticker_engine.increment_epoch();
        });
        let error = bindings
            .openflow_plugin_guest_fixture()
            .call_spin(&mut store)
            .await
            .expect_err("spin must be interrupted by the epoch ticker");
        ticker.join().expect("join epoch ticker");
        assert_eq!(
            *error.downcast_ref::<Trap>().expect("trap error"),
            Trap::Interrupt
        );
    });
}

#[test]
fn resource_limiter_refuses_memory_growth() {
    run(async {
        let engine = engine().expect("create engine");
        let component = encode_component(&engine, "spike-fixture-plugin", fixture_wat());
        let mut store = Store::new(&engine, FixtureHost::new(2));
        store.limiter(|host| &mut host.limits);
        store.set_epoch_deadline(1_000_000);
        store.set_fuel(FUEL_PER_CALL).expect("set fuel");

        let linker = Linker::new(&engine);
        let bindings = fixture_bindings::SpikeFixturePlugin::instantiate_async(
            &mut store, &component, &linker,
        )
        .await
        .expect("instantiate fixture component");

        let failure = bindings
            .openflow_plugin_guest_fixture()
            .call_grow(&mut store, 4)
            .await
            .expect("call grow")
            .expect_err("memory growth must be refused");
        assert_eq!(failure.code, "resource_limit");
    });
}

#[test]
fn guest_trap_is_reported_to_the_host() {
    run(async {
        let engine = engine().expect("create engine");
        let component = encode_component(&engine, "spike-fixture-plugin", fixture_wat());
        let mut store = Store::new(&engine, FixtureHost::new(64));
        store.limiter(|host| &mut host.limits);
        store.set_epoch_deadline(1_000_000);
        store.set_fuel(FUEL_PER_CALL).expect("set fuel");

        let linker = Linker::new(&engine);
        let bindings = fixture_bindings::SpikeFixturePlugin::instantiate_async(
            &mut store, &component, &linker,
        )
        .await
        .expect("instantiate fixture component");

        let error = bindings
            .openflow_plugin_guest_fixture()
            .call_trap(&mut store)
            .await
            .expect_err("trap must fail the call");
        assert_eq!(
            *error.downcast_ref::<Trap>().expect("trap error"),
            Trap::UnreachableCodeReached
        );
    });
}
