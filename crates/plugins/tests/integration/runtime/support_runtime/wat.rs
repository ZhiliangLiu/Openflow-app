use std::error::Error;
use std::path::Path;

const OK_RESULT: &str = r#"(i32.store8 (i32.const 512) (i32.const 0))
    (i32.const 512)"#;

const INVALID_RENDER: &str = r#"(i32.store8 (i32.const 512) (i32.const 0))
    (i32.store (i32.const 516) (i32.const 16))
    (i32.store (i32.const 520) (i32.const 1))
    (i32.const 512)"#;

const BAD_STATUS_INVOKE: &str = r#"(call $set-status
      (local.get 2) (local.get 3)
      (i32.const 64) (i32.const 13)
      (i32.const 1)
      (i32.const 600))
    (if (i32.eqz (i32.load8_u (i32.const 600)))
      (then
        (i32.store8 (i32.const 512) (i32.const 0))
        (return (i32.const 512))))
    (i32.store8 (i32.const 512) (i32.const 1))
    (i32.store (i32.const 516) (i32.const 96))
    (i32.store (i32.const 520) (i32.const 25))
    (i32.store (i32.const 524) (i32.const 0))
    (i32.const 512)"#;

const SET_STATUS_IMPORT: &str = r#"(import "openflow:plugin/host-node@1.0.0" "set-status"
    (func $set-status (param i32 i32 i32 i32 i32 i32)))"#;

const MISSING_LEASE_IMPORT: &str = r#"(import "openflow:plugin/host-node@1.0.0" "read-input"
    (func $read-input (param i32 i32 i32)))"#;

const MISSING_LEASE_INVOKE: &str = r#"(call $read-input (i32.const 64) (i32.const 13) (i32.const 600))
    (if (i32.load8_u (i32.const 600))
      (then
        (i32.store8 (i32.const 512) (i32.const 1))
        (i32.store (i32.const 516) (i32.load offset=4 (i32.const 600)))
        (i32.store (i32.const 520) (i32.load offset=8 (i32.const 600)))
        (i32.store (i32.const 524) (i32.const 0))
        (return (i32.const 512))))
    (i32.store8 (i32.const 512) (i32.const 0))
    (i32.const 512)"#;

pub fn unknown_import() -> Result<Vec<u8>, Box<dyn Error>> {
    Ok(wat::parse_str(
        r#"(component
  (import "test:bad/thing"
    (instance
      (export "ping" (func)))))"#,
    )?)
}

pub fn missing_exports() -> Result<Vec<u8>, Box<dyn Error>> {
    Ok(wat::parse_str("(component)")?)
}

pub fn mistyped_exports() -> Result<Vec<u8>, Box<dyn Error>> {
    Ok(wat::parse_str(
        r#"(component
  (core module $m
    (func (export "activate") (param i32)))
  (core instance $i (instantiate $m))
  (func (export "activate") (param "unexpected" u32)
    (canon lift (core func $i "activate"))))"#,
    )?)
}

pub fn core_module() -> Result<Vec<u8>, Box<dyn Error>> {
    Ok(wat::parse_str("(module)")?)
}

pub fn interactive_activate_trap() -> Result<Vec<u8>, Box<dyn Error>> {
    interactive_component("(unreachable)", "", INVALID_RENDER, "", OK_RESULT)
}

pub fn interactive_trap_render() -> Result<Vec<u8>, Box<dyn Error>> {
    interactive_component(OK_RESULT, "", "(unreachable)", "", OK_RESULT)
}

pub fn interactive_invalid_settings() -> Result<Vec<u8>, Box<dyn Error>> {
    interactive_component(OK_RESULT, "", INVALID_RENDER, "", OK_RESULT)
}

pub fn interactive_deactivate_hang() -> Result<Vec<u8>, Box<dyn Error>> {
    interactive_component(OK_RESULT, "(loop (br 0))", INVALID_RENDER, "", OK_RESULT)
}

pub fn interactive_v1_0_missing_lease() -> Result<Vec<u8>, Box<dyn Error>> {
    interactive_component(
        OK_RESULT,
        "",
        INVALID_RENDER,
        MISSING_LEASE_IMPORT,
        MISSING_LEASE_INVOKE,
    )
}

pub fn interactive_bad_status_label() -> Result<Vec<u8>, Box<dyn Error>> {
    interactive_component(
        OK_RESULT,
        "",
        INVALID_RENDER,
        SET_STATUS_IMPORT,
        BAD_STATUS_INVOKE,
    )
}

fn interactive_component(
    activate: &str,
    deactivate: &str,
    render: &str,
    imports: &str,
    invoke: &str,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let text = format!(
        r#"(module
  {imports}
  (memory (export "memory") 1)
  (global $heap (mut i32) (i32.const 4096))
  (data (i32.const 16) "{{")
  (data (i32.const 64) "not.permitted")
  (data (i32.const 96) "plugins.permission_denied")
  (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32)
    (local $pointer i32)
    (global.get $heap)
    (local.set $pointer)
    (global.set $heap
      (i32.and
        (i32.add (i32.add (global.get $heap) (local.get 3)) (i32.const 7))
        (i32.const -8)))
    (local.get $pointer))
  (func (export "openflow:plugin/guest-lifecycle@1.0.0#activate") (result i32)
    {activate})
  (func (export "openflow:plugin/guest-lifecycle@1.0.0#deactivate")
    {deactivate})
  (func (export "openflow:plugin/guest-lifecycle@1.0.0#on-host-event")
    (param i32 i32 i32 i32 i32 i32 i64) (result i32)
    (i32.store8 (i32.const 512) (i32.const 0))
    (i32.const 512))
  (func (export "openflow:plugin/guest-ui@1.0.0#render-settings") (result i32)
    {render})
  (func (export "openflow:plugin/guest-ui@1.0.0#on-settings-event") (param i32 i32) (result i32)
    {render})
  (func (export "openflow:plugin/guest-node-actions@1.0.0#invoke")
    (param i32 i32 i32 i32 i32) (result i32)
    {invoke})
)"#
    );
    component_from_world("interactive-plugin", &text)
}

fn component_from_world(world_name: &str, text: &str) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut resolve = wit_parser::Resolve::default();
    let wit_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("wit");
    let (package, _sources) = resolve.push_path(&wit_path)?;
    let world = resolve.select_world(&[package], Some(world_name))?;
    let mut module = wat::parse_str(text)?;
    wit_component::embed_component_metadata(
        &mut module,
        &resolve,
        world,
        wit_component::StringEncoding::UTF8,
        false,
    )?;
    let bytes = wit_component::ComponentEncoder::default()
        .module(&module)?
        .validate(true)
        .encode()?;
    Ok(bytes)
}
