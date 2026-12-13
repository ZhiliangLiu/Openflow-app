use std::io::{Cursor, Write};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

pub const SETTINGS_MANIFEST: &str = r#"schema_version = 1
id = "example.preferences"
name = "Example Preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"

[permissions]

[contributions]
settings_page = true

[config.fields.compact]
type = "boolean"
default = false
"#;

pub const NODE_ACTION_MANIFEST: &str = r#"schema_version = 1
id = "example.captions"
name = "Example Captions"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"

[permissions]
network_origins = ["https://captions.example.com"]
node_read = true
node_status = true

[contributions]
[[contributions.node_actions]]
id = "caption-image"
label_key = "actions.caption"
node_types = ["image"]
"#;

pub const MEDIA_MANIFEST: &str = r#"schema_version = 1
id = "example.media"
name = "Example Media"
version = "1.0.0"
world = "media-provider-plugin"
wit_version = "1.0.0"

[permissions]
network_origins = ["https://media.example.com"]

[contributions]
[[contributions.media_providers]]
id = "example-media"
"#;

pub const SETTINGS_LOCALE_EN: &str =
    r#"{"actions.caption":"Caption image","example.running":"Running"}"#;
pub const NODE_ACTION_LOCALE_EN: &str =
    r#"{"actions.caption":"Caption image","example.running":"Running"}"#;
pub const MEDIA_LOCALE_EN: &str = r#"{"media.catalog":"Example models"}"#;

const SCRATCH: u32 = 512;
const RESULT: u32 = 640;
const ARTIFACT: u32 = 1024;
const COUNTER: u32 = 1200;
const DATA_BASE: u32 = 2048;

const INTERACTIVE_SETTINGS_TREE: &str = r#"{"id":"preferences.root","type":"column","spacing":"normal","alignment":"start","children":[{"id":"preferences.heading","type":"heading","labelKey":"Example preferences"},{"id":"preferences.text","type":"text","labelKey":"Configure the example plugin."},{"id":"preferences.divider","type":"divider"},{"id":"preferences.badge","type":"badge","labelKey":"Ready","tone":"success"},{"id":"preferences.callout","type":"callout","labelKey":"Changes apply immediately.","tone":"neutral"},{"id":"preferences.row","type":"row","spacing":"tight","alignment":"center","children":[{"id":"preferences.button","type":"button","labelKey":"Run example","a11yKey":"Run the example action","variant":"primary","disabled":false}]},{"id":"preferences.switch","type":"switch","labelKey":"Compact mode","a11yKey":"Compact mode switch","value":true,"disabled":false},{"id":"preferences.input","type":"textInput","labelKey":"Display name","a11yKey":"Display name input","value":"Example","disabled":false,"placeholderKey":"Enter a name"},{"id":"preferences.progress","type":"progress","value":0.5}]}"#;

const INTERACTIVE_EVENT_TREE: &str = r#"{"id":"preferences.event","type":"column","spacing":"tight","alignment":"start","children":[{"id":"preferences.event.text","type":"text","labelKey":"Settings were updated."}]}"#;

const LIMITS_DEFAULT_TREE: &str = r#"{"id":"limits.root","type":"column","spacing":"tight","alignment":"start","children":[{"id":"limits.text","type":"text","labelKey":"Limits fixture"}]}"#;

const LIMITS_LOOP: &str = "\"loop\"";
const LIMITS_GROW: &str = "\"grow\"";
const LIMITS_TRAP: &str = "\"trap\"";
const LIMITS_HANG: &str = "\"hang\"";
const LIMITS_DEACTIVATE_TRAP_A: &str = "\"deactivateTrap\":true";
const LIMITS_ACTIVATE_TRAP_A: &str = "\"activateTrap\":true";
const LIMITS_ACTIVATE_TRAP_B: &str = "\"activateTrap\": true";
const LIMITS_DEACTIVATE_TRAP_B: &str = "\"deactivateTrap\": true";
const LIMITS_URL: &str = "https://api.example.com/fixture";

const MEDIA_DESCRIPTOR: &str = r#"{"provider":"example","models":[{"id":"example-image","mediaType":"image"},{"id":"example-video","mediaType":"video"}]}"#;
const MEDIA_SCHEMAS: &str = r#"{"example-image":{"prompt":{"type":"string"}},"example-video":{"prompt":{"type":"string"}}}"#;
const MEDIA_REMOTE_ID: &str = "task-1";
const MEDIA_EXTRA: &str = "{}";
const MEDIA_BYTES: &str = "fixture-bytes";
const MEDIA_PRICE: &str = r#"{"amount":"1.00","currency":"USD"}"#;
const MEDIA_BALANCE: &str = r#"{"amount":"10.00","currency":"USD"}"#;

const REALLOC: &str = r#"  (func (export "cabi_realloc") (param $old_pointer i32) (param $old_size i32) (param $align i32) (param $new_size i32) (result i32)
    (local $pointer i32)
    (global.get $heap)
    (local.set $pointer)
    (global.set $heap
      (i32.add (global.get $heap)
        (i32.and (i32.add (local.get $new_size) (i32.const 7)) (i32.const -8))))
    (if (i32.gt_u (global.get $heap) (i32.shl (memory.size) (i32.const 16)))
      (then
        (drop (memory.grow
          (i32.add
            (i32.shr_u
              (i32.sub (global.get $heap) (i32.shl (memory.size) (i32.const 16)))
              (i32.const 16))
            (i32.const 1))))))
    (local.get $pointer))
"#;

const STRLEN_AND_CONTAINS: &str = r#"  (func $contains (param $haystack i32) (param $haystack_length i32) (param $needle i32) (param $needle_length i32) (result i32)
    (local $index i32)
    (local $needle_index i32)
    (local $last_start i32)
    (if (i32.eqz (local.get $needle_length))
      (then (return (i32.const 1))))
    (if (i32.lt_u (local.get $haystack_length) (local.get $needle_length))
      (then (return (i32.const 0))))
    (local.set $last_start (i32.sub (local.get $haystack_length) (local.get $needle_length)))
    (block $done
      (loop $outer
        (if (i32.gt_u (local.get $index) (local.get $last_start))
          (then (br $done)))
        (local.set $needle_index (i32.const 0))
        (block $mismatch
          (loop $inner
            (if (i32.ge_u (local.get $needle_index) (local.get $needle_length))
              (then (return (i32.const 1))))
            (if (i32.ne
                  (i32.load8_u
                    (i32.add (local.get $haystack)
                      (i32.add (local.get $index) (local.get $needle_index))))
                  (i32.load8_u
                    (i32.add (local.get $needle) (local.get $needle_index))))
              (then (br $mismatch)))
            (local.set $needle_index (i32.add (local.get $needle_index) (i32.const 1)))
            (br $inner)))
        (local.set $index (i32.add (local.get $index) (i32.const 1)))
        (br $outer)))
    (i32.const 0))
"#;

pub fn interactive_minimal() -> Vec<u8> {
    build_component("interactive-plugin", &interactive_minimal_wat())
}

pub fn interactive_limits() -> Vec<u8> {
    build_component("interactive-plugin", &interactive_limits_wat())
}

pub fn media_minimal() -> Vec<u8> {
    build_component("media-provider-plugin", &media_minimal_wat())
}

pub fn package(manifest_toml: &str, component: &[u8], locales: &[(&str, &str)]) -> Vec<u8> {
    match try_package(manifest_toml, component, locales) {
        Ok(bytes) => bytes,
        Err(error) => {
            logging::error!(error = %error, "failed to build plugin package fixture");
            Vec::new()
        }
    }
}

fn try_package(
    manifest_toml: &str,
    component: &[u8],
    locales: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644);
    writer
        .start_file("plugin.toml", options)
        .map_err(|error| error.to_string())?;
    writer
        .write_all(manifest_toml.as_bytes())
        .map_err(|error| error.to_string())?;
    writer
        .start_file("plugin.wasm", options)
        .map_err(|error| error.to_string())?;
    writer
        .write_all(component)
        .map_err(|error| error.to_string())?;
    for (locale, json) in locales {
        writer
            .start_file(format!("i18n/{locale}.json"), options)
            .map_err(|error| error.to_string())?;
        writer
            .write_all(json.as_bytes())
            .map_err(|error| error.to_string())?;
    }
    let cursor = writer.finish().map_err(|error| error.to_string())?;
    Ok(cursor.into_inner())
}

fn build_component(world: &str, wat: &str) -> Vec<u8> {
    match try_build_component(world, wat) {
        Ok(bytes) => bytes,
        Err(error) => {
            logging::error!(error = %error, "failed to build plugin component fixture");
            Vec::new()
        }
    }
}

fn try_build_component(world: &str, wat: &str) -> Result<Vec<u8>, String> {
    let mut resolve = wit_parser::Resolve::default();
    let wit_path = format!("{}/wit", env!("CARGO_MANIFEST_DIR"));
    let (package, _sources) = resolve
        .push_path(wit_path)
        .map_err(|error| error.to_string())?;
    let world = resolve
        .select_world(&[package], Some(world))
        .map_err(|error| error.to_string())?;
    let mut module = wat::parse_str(wat).map_err(|error| error.to_string())?;
    wit_component::embed_component_metadata(
        &mut module,
        &resolve,
        world,
        wit_component::StringEncoding::UTF8,
        false,
    )
    .map_err(|error| error.to_string())?;
    wit_component::ComponentEncoder::default()
        .module(&module)
        .map_err(|error| error.to_string())?
        .validate(true)
        .encode()
        .map_err(|error| error.to_string())
}

fn interactive_minimal_wat() -> String {
    let mut layout = DataLayout::new();
    let settings = layout.add(INTERACTIVE_SETTINGS_TREE);
    let event = layout.add(INTERACTIVE_EVENT_TREE);
    let status = layout.add("example.running");
    let imports = r#"  (import "openflow:plugin/host-node@1.0.0" "read-input" (func $read-input (param i32 i32 i32)))
  (import "openflow:plugin/host-node@1.0.0" "set-status" (func $set-status (param i32 i32 i32 i32 i32 i32)))
  (import "openflow:plugin/host-node@1.0.0" "clear-status" (func $clear-status (param i32 i32 i32)))
"#;
    let functions = format!(
        r#"  (func (export "openflow:plugin/guest-lifecycle@1.0.0#activate") (result i32)
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-lifecycle@1.0.0#deactivate"))
  (func (export "openflow:plugin/guest-lifecycle@1.0.0#on-host-event") (param i32 i32 i32 i32 i32 i32 i64) (result i32)
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-ui@1.0.0#render-settings") (result i32)
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {string_pointer}) (i32.const {settings_pointer}))
    (i32.store (i32.const {string_length}) (i32.const {settings_length}))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-ui@1.0.0#on-settings-event") (param i32 i32) (result i32)
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {string_pointer}) (i32.const {event_pointer}))
    (i32.store (i32.const {string_length}) (i32.const {event_length}))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-node-actions@1.0.0#invoke")
    (param $action_pointer i32) (param $action_length i32)
    (param $node_pointer i32) (param $node_length i32)
    (param $media_type i32) (result i32)
    (call $read-input (local.get $node_pointer) (local.get $node_length) (i32.const {scratch}))
    (call $set-status
      (local.get $node_pointer) (local.get $node_length)
      (i32.const {status_pointer}) (i32.const {status_length})
      (i32.const 1)
      (i32.const {scratch}))
    (call $clear-status (local.get $node_pointer) (local.get $node_length) (i32.const {scratch}))
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result}))
"#,
        result = RESULT,
        scratch = SCRATCH,
        string_pointer = RESULT + 4,
        string_length = RESULT + 8,
        settings_pointer = settings.pointer,
        settings_length = settings.length,
        event_pointer = event.pointer,
        event_length = event.length,
        status_pointer = status.pointer,
        status_length = status.length,
    );
    assemble(imports, layout, &functions)
}

fn interactive_limits_wat() -> String {
    let mut layout = DataLayout::new();
    let default_tree = layout.add(LIMITS_DEFAULT_TREE);
    let loop_marker = layout.add(LIMITS_LOOP);
    let grow_marker = layout.add(LIMITS_GROW);
    let trap_marker = layout.add(LIMITS_TRAP);
    let hang_marker = layout.add(LIMITS_HANG);
    let deactivate_a = layout.add(LIMITS_DEACTIVATE_TRAP_A);
    let deactivate_b = layout.add(LIMITS_DEACTIVATE_TRAP_B);
    let activate_trap_a = layout.add(LIMITS_ACTIVATE_TRAP_A);
    let activate_trap_b = layout.add(LIMITS_ACTIVATE_TRAP_B);
    let url = layout.add(LIMITS_URL);
    let imports = r#"  (import "openflow:plugin/host-core@1.0.0" "get-config" (func $get-config (param i32)))
  (import "openflow:plugin/host-http@1.0.0" "send" (func $http-send (param i32 i32 i32 i32 i32 i32 i32 i32 i32 i32)))
"#;
    let functions = format!(
        r#"  (func $grow_until_limit (result i32)
    (local $result i32)
    (loop $again
      (local.set $result (memory.grow (i32.const 16)))
      (if (i32.ne (local.get $result) (i32.const -1))
        (then (br $again))))
    (i32.const 1))
  (func (export "openflow:plugin/guest-lifecycle@1.0.0#activate") (result i32)
    (call $get-config (i32.const {scratch}))
    (if (i32.eqz (i32.load8_u (i32.const {scratch})))
      (then
        (if (i32.or
              (call $contains
                (i32.load (i32.const {config_json_pointer}))
                (i32.load (i32.const {config_json_length}))
                (i32.const {activate_trap_a_pointer}) (i32.const {activate_trap_a_length}))
              (call $contains
                (i32.load (i32.const {config_json_pointer}))
                (i32.load (i32.const {config_json_length}))
                (i32.const {activate_trap_b_pointer}) (i32.const {activate_trap_b_length})))
          (then (unreachable)))))
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-lifecycle@1.0.0#deactivate")
    (call $get-config (i32.const {scratch}))
    (if (i32.eqz (i32.load8_u (i32.const {scratch})))
      (then
        (if (i32.or
              (call $contains
                (i32.load (i32.const {config_json_pointer}))
                (i32.load (i32.const {config_json_length}))
                (i32.const {deactivate_a_pointer}) (i32.const {deactivate_a_length}))
              (call $contains
                (i32.load (i32.const {config_json_pointer}))
                (i32.load (i32.const {config_json_length}))
                (i32.const {deactivate_b_pointer}) (i32.const {deactivate_b_length})))
          (then (unreachable))))))
  (func (export "openflow:plugin/guest-lifecycle@1.0.0#on-host-event") (param i32 i32 i32 i32 i32 i32 i64) (result i32)
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-ui@1.0.0#render-settings") (result i32)
    (call $get-config (i32.const {scratch}))
    (if (i32.eqz (i32.load8_u (i32.const {scratch})))
      (then
        (if (call $contains
              (i32.load (i32.const {config_json_pointer}))
              (i32.load (i32.const {config_json_length}))
              (i32.const {loop_pointer}) (i32.const {loop_length}))
          (then
            (loop (br 0))
            (unreachable)))
        (if (call $contains
              (i32.load (i32.const {config_json_pointer}))
              (i32.load (i32.const {config_json_length}))
              (i32.const {grow_pointer}) (i32.const {grow_length}))
          (then
            (if (call $grow_until_limit)
              (then (unreachable)))))
        (if (call $contains
              (i32.load (i32.const {config_json_pointer}))
              (i32.load (i32.const {config_json_length}))
              (i32.const {trap_pointer}) (i32.const {trap_length}))
          (then (unreachable)))
        (if (call $contains
              (i32.load (i32.const {config_json_pointer}))
              (i32.load (i32.const {config_json_length}))
              (i32.const {hang_pointer}) (i32.const {hang_length}))
          (then
            (call $http-send
              (i32.const 0)
              (i32.const {url_pointer}) (i32.const {url_length})
              (i32.const 0) (i32.const 0)
              (i32.const 0) (i32.const 0) (i32.const 0)
              (i32.const 0)
              (i32.const {scratch}))))))
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {string_pointer}) (i32.const {default_pointer}))
    (i32.store (i32.const {string_length}) (i32.const {default_length}))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-ui@1.0.0#on-settings-event") (param i32 i32) (result i32)
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {string_pointer}) (i32.const {default_pointer}))
    (i32.store (i32.const {string_length}) (i32.const {default_length}))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-node-actions@1.0.0#invoke")
    (param $action_pointer i32) (param $action_length i32)
    (param $node_pointer i32) (param $node_length i32)
    (param $media_type i32) (result i32)
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result}))
{contains}
"#,
        result = RESULT,
        scratch = SCRATCH,
        config_json_pointer = SCRATCH + 12,
        config_json_length = SCRATCH + 16,
        string_pointer = RESULT + 4,
        string_length = RESULT + 8,
        default_pointer = default_tree.pointer,
        default_length = default_tree.length,
        loop_pointer = loop_marker.pointer,
        loop_length = loop_marker.length,
        grow_pointer = grow_marker.pointer,
        grow_length = grow_marker.length,
        trap_pointer = trap_marker.pointer,
        trap_length = trap_marker.length,
        hang_pointer = hang_marker.pointer,
        hang_length = hang_marker.length,
        deactivate_a_pointer = deactivate_a.pointer,
        deactivate_a_length = deactivate_a.length,
        deactivate_b_pointer = deactivate_b.pointer,
        deactivate_b_length = deactivate_b.length,
        activate_trap_a_pointer = activate_trap_a.pointer,
        activate_trap_a_length = activate_trap_a.length,
        activate_trap_b_pointer = activate_trap_b.pointer,
        activate_trap_b_length = activate_trap_b.length,
        url_pointer = url.pointer,
        url_length = url.length,
        contains = STRLEN_AND_CONTAINS,
    );
    assemble(imports, layout, &functions)
}

fn media_minimal_wat() -> String {
    let mut layout = DataLayout::new();
    let descriptor = layout.add(MEDIA_DESCRIPTOR);
    let schemas = layout.add(MEDIA_SCHEMAS);
    let remote_id = layout.add(MEDIA_REMOTE_ID);
    let extra = layout.add(MEDIA_EXTRA);
    let bytes = layout.add(MEDIA_BYTES);
    let price = layout.add(MEDIA_PRICE);
    let balance = layout.add(MEDIA_BALANCE);
    let imports = "";
    let functions = format!(
        r#"  (func (export "openflow:plugin/guest-lifecycle@1.0.0#activate") (result i32)
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-lifecycle@1.0.0#deactivate"))
  (func (export "openflow:plugin/guest-lifecycle@1.0.0#on-host-event") (param i32 i32 i32 i32 i32 i32 i64) (result i32)
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-media-provider@1.0.0#bind")
    (param i32 i32 i32 i32) (result i32)
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {bind_descriptor}) (i32.const {descriptor_pointer}))
    (i32.store (i32.const {bind_descriptor_length}) (i32.const {descriptor_length}))
    (i32.store (i32.const {bind_schemas}) (i32.const {schemas_pointer}))
    (i32.store (i32.const {bind_schemas_length}) (i32.const {schemas_length}))
    (i32.store (i32.const {bind_legacy_pointer}) (i32.const 0))
    (i32.store (i32.const {bind_legacy_length}) (i32.const 0))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-media-provider@1.0.0#generate")
    (param i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32) (result i32)
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store8 (i32.const {generate_tag}) (i32.const 0))
    (i32.store8 (i32.const {generate_option}) (i32.const 1))
    (i32.store (i32.const {generate_remote_pointer}) (i32.const {remote_pointer}))
    (i32.store (i32.const {generate_remote_length}) (i32.const {remote_length}))
    (i32.store (i32.const {generate_extra_pointer}) (i32.const {extra_pointer}))
    (i32.store (i32.const {generate_extra_length}) (i32.const {extra_length}))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-media-provider@1.0.0#resume")
    (param i32 i32 i32 i32 i32) (result i32)
    (if (i32.eqz (i32.load (i32.const {counter})))
      (then
        (i32.store (i32.const {counter}) (i32.const 1))
        (i32.store8 (i32.const {result}) (i32.const 0))
        (i32.store8 (i32.const {poll_tag}) (i32.const 0))
        (i32.store8 (i32.const {poll_payload}) (i32.const 0))
        (i32.store (i32.const {poll_progress}) (i32.const 0))
        (return (i32.const {result}))))
    (i32.store8 (i32.const {artifact}) (i32.const 1))
    (i32.store (i32.const {artifact_media}) (i32.const 0))
    (i32.store (i32.const {artifact_bytes}) (i32.const {bytes_pointer}))
    (i32.store (i32.const {artifact_bytes_length}) (i32.const {bytes_length}))
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store8 (i32.const {poll_tag}) (i32.const 1))
    (i32.store (i32.const {poll_payload}) (i32.const {artifact}))
    (i32.store (i32.const {poll_progress}) (i32.const 1))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-media-provider@1.0.0#cancel")
    (param i32 i32 i32 i32 i32) (result i32)
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store8 (i32.const {cancel_tag}) (i32.const 0))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-media-provider@1.0.0#price")
    (param i32 i32 i32 i32 i32 i32 i32 i32) (result i32)
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store8 (i32.const {option_tag}) (i32.const 1))
    (i32.store (i32.const {option_pointer}) (i32.const {price_pointer}))
    (i32.store (i32.const {option_length}) (i32.const {price_length}))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-media-provider@1.0.0#balance") (result i32)
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store8 (i32.const {option_tag}) (i32.const 1))
    (i32.store (i32.const {option_pointer}) (i32.const {balance_pointer}))
    (i32.store (i32.const {option_length}) (i32.const {balance_length}))
    (i32.const {result}))
"#,
        result = RESULT,
        bind_descriptor = RESULT + 4,
        bind_descriptor_length = RESULT + 8,
        bind_schemas = RESULT + 12,
        bind_schemas_length = RESULT + 16,
        bind_legacy_pointer = RESULT + 20,
        bind_legacy_length = RESULT + 24,
        generate_tag = RESULT + 4,
        generate_option = RESULT + 8,
        generate_remote_pointer = RESULT + 12,
        generate_remote_length = RESULT + 16,
        generate_extra_pointer = RESULT + 20,
        generate_extra_length = RESULT + 24,
        poll_tag = RESULT + 4,
        poll_payload = RESULT + 8,
        poll_progress = RESULT + 12,
        cancel_tag = RESULT + 4,
        option_tag = RESULT + 4,
        option_pointer = RESULT + 8,
        option_length = RESULT + 12,
        counter = COUNTER,
        artifact = ARTIFACT,
        artifact_media = ARTIFACT + 8,
        artifact_bytes = ARTIFACT + 12,
        artifact_bytes_length = ARTIFACT + 16,
        descriptor_pointer = descriptor.pointer,
        descriptor_length = descriptor.length,
        schemas_pointer = schemas.pointer,
        schemas_length = schemas.length,
        remote_pointer = remote_id.pointer,
        remote_length = remote_id.length,
        extra_pointer = extra.pointer,
        extra_length = extra.length,
        bytes_pointer = bytes.pointer,
        bytes_length = bytes.length,
        price_pointer = price.pointer,
        price_length = price.length,
        balance_pointer = balance.pointer,
        balance_length = balance.length,
    );
    assemble(imports, layout, &functions)
}

fn assemble(imports: &str, layout: DataLayout, functions: &str) -> String {
    let (data, heap) = layout.finish();
    let pages = ((heap as usize) / 65536 + 2).max(4);
    format!(
        "(module\n{imports}  (memory (export \"memory\") {pages})\n  (global $heap (mut i32) (i32.const {heap}))\n{REALLOC}{data}{functions})\n"
    )
}

struct DataLayout {
    next: u32,
    segments: Vec<(u32, String)>,
}

impl DataLayout {
    fn new() -> Self {
        Self {
            next: DATA_BASE,
            segments: Vec::new(),
        }
    }

    fn add(&mut self, text: &str) -> StringReference {
        let pointer = self.next;
        let bytes = text.as_bytes();
        self.segments.push((pointer, wat_string(bytes)));
        self.next = align4(pointer.saturating_add(bytes.len() as u32));
        StringReference {
            pointer,
            length: bytes.len() as u32,
        }
    }

    fn finish(self) -> (String, u32) {
        let mut data = String::new();
        for (pointer, escaped) in self.segments {
            data.push_str(&format!("  (data (i32.const {pointer}) \"{escaped}\")\n"));
        }
        let heap = align8(self.next.saturating_add(16));
        (data, heap)
    }
}

#[derive(Clone, Copy)]
struct StringReference {
    pointer: u32,
    length: u32,
}

fn align4(value: u32) -> u32 {
    value.saturating_add(3) & !3
}

fn align8(value: u32) -> u32 {
    value.saturating_add(7) & !7
}

fn wat_string(bytes: &[u8]) -> String {
    let mut escaped = String::new();
    for byte in bytes {
        match byte {
            b'"' => escaped.push_str("\\\""),
            b'\\' => escaped.push_str("\\\\"),
            0x20..=0x7e => escaped.push(*byte as char),
            _ => escaped.push_str(&format!("\\{byte:02x}")),
        }
    }
    escaped
}
