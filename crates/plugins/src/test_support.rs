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

pub const MEDIA_V1_2_MANIFEST: &str = r#"schema_version = 1
id = "example.media-v12"
name = "Example Media 1.2"
version = "1.2.0"
world = "media-provider-plugin"
wit_version = "1.2.0"

[permissions]
network_origins = ["https://media.example.com"]
loopback = true

[contributions]
[[contributions.media_providers]]
id = "example-media-v12"
"#;

pub const MEDIA_V1_1_MANIFEST: &str = r#"schema_version = 1
id = "example.media-v11"
name = "Example Media 1.1"
version = "1.1.0"
world = "media-provider-plugin"
wit_version = "1.1.0"

[permissions]
network_origins = ["https://media.example.com"]

[contributions]
[[contributions.media_providers]]
id = "example-media-v11"
"#;

pub const INTERACTIVE_V1_3_MANIFEST: &str = r#"schema_version = 1
id = "example.enhance"
name = "Example Enhance"
version = "1.3.0"
world = "interactive-plugin"
wit_version = "1.3.0"

[permissions]
node_read = true
node_status = true
node_write = true
storage = true

[contributions]
[[contributions.node_actions]]
id = "enhance-image"
label_key = "actions.enhance"
node_types = ["image"]
"#;

pub const INTERACTIVE_V1_3_LOCALE_EN: &str =
    r#"{"actions.enhance":"Enhance image","example.running":"Running"}"#;

pub const INTERACTIVE_V1_4_MANIFEST: &str = r#"schema_version = 1
id = "example.assistant"
name = "Example Assistant"
version = "1.4.0"
world = "interactive-plugin"
wit_version = "1.4.0"

[permissions]
storage = true
assistant_prompt = true
assistant_prompt_replace = true
assistant_input = true
assistant_observe = true
assistant_tools = true
assistant_commands = true

[contributions]
settings_page = true

[contributions.assistant]
short_name = "helper"
skills = false
teams = false

[contributions.assistant.sections]
scopes = ["main", "child", "scheduled", "prompt-help"]
on_failure = "skip"
timeout_secs = 5
replace_all = true

[contributions.assistant.before_turn]
scopes = ["main"]
on_failure = "skip"
timeout_secs = 5

[contributions.assistant.after_assistant]
scopes = ["main"]
on_failure = "block"
timeout_secs = 5

[[contributions.assistant.tools]]
name = "lookup"
description_key = "tools.lookup.description"
parameters_schema = "tools/lookup.schema.json"
access = "read"
scopes = ["main"]
timeout_secs = 30

[[contributions.assistant.commands]]
name = "mode"
label_key = "commands.mode.label"
description_key = "commands.mode.description"
"#;
pub const INTERACTIVE_V1_4_LOCALE_EN: &str = r#"{"actions.enhance":"Enhance image","example.running":"Running","tools.lookup.description":"Lookup","commands.mode.label":"Mode","commands.mode.description":"Switch mode"}"#;

pub const INTERACTIVE_V1_5_MANIFEST: &str = r#"schema_version = 1
id = "example.assistant-v15"
name = "Example Assistant 1.5"
version = "1.5.0"
world = "interactive-plugin"
wit_version = "1.5.0"

[permissions]
storage = true
assistant_prompt = true
assistant_prompt_replace = true
assistant_input = true
assistant_observe = true
assistant_tools = true
assistant_commands = true
assistant_step = true
assistant_request_view = true
assistant_history = true
assistant_stream = true
assistant_retry = true
assistant_model_params = true
assistant_tool_results = true
assistant_policy = true
assistant_surface = true
workspace_read = true

[contributions]
settings_page = true

[contributions.assistant]
short_name = "helper"
skills = false
teams = false

[contributions.assistant.sections]
scopes = ["main", "child", "scheduled", "prompt-help"]
on_failure = "skip"
timeout_ms = 500
replace_all = true
"#;
pub const INTERACTIVE_V1_4_TOOL_SCHEMA: &str = r#"{"type":"object","properties":{"query":{"type":"string"}}}"#;
pub const SETTINGS_LOCALE_EN: &str =
    r#"{"actions.caption":"Caption image","example.running":"Running"}"#;
pub const NODE_ACTION_LOCALE_EN: &str =
    r#"{"actions.caption":"Caption image","example.running":"Running"}"#;
pub const NODE_ACTION_LOCALE_ZH_CN: &str =
    r#"{"actions.caption":"为图像添加说明","example.running":"运行中"}"#;
pub const MEDIA_LOCALE_EN: &str = r#"{"media.catalog":"Example models"}"#;

const SCRATCH: u32 = 512;
const RESULT: u32 = 640;
const ARTIFACT: u32 = 1024;
const COUNTER: u32 = 1200;
const DATA_BASE: u32 = 2048;

const INTERACTIVE_SETTINGS_TREE: &str = r#"{"id":"preferences.root","type":"column","spacing":"normal","alignment":"start","children":[{"id":"preferences.heading","type":"heading","text":"Example preferences"},{"id":"preferences.text","type":"text","labelKey":"Configure the example plugin."},{"id":"preferences.divider","type":"divider"},{"id":"preferences.badge","type":"badge","text":"Ready","tone":"success"},{"id":"preferences.callout","type":"callout","text":"Changes apply immediately.","tone":"neutral"},{"id":"preferences.row","type":"row","spacing":"tight","alignment":"center","children":[{"id":"preferences.button","type":"button","labelKey":"Run example","a11yKey":"Run the example action","variant":"primary","disabled":false}]},{"id":"preferences.switch","type":"switch","labelKey":"Compact mode","a11yKey":"Compact mode switch","value":true,"disabled":false},{"id":"preferences.input","type":"textInput","labelKey":"Display name","a11yKey":"Display name input","value":"Example","disabled":false,"placeholderKey":"Enter a name"},{"id":"preferences.template","type":"textInput","labelKey":"Prompt template","a11yKey":"Prompt template editor","value":"Rewrite the selected prompt with a clear, concise tone.","disabled":false,"placeholderKey":"Write a reusable prompt template","multiline":true,"rows":4},{"id":"preferences.preset","type":"select","labelKey":"Default preset","a11yKey":"Default preset selector","value":"balanced","disabled":false,"options":[{"value":"balanced","labelKey":"Balanced"},{"value":"creative","text":"Creative"}]},{"id":"preferences.templates.heading","type":"heading","text":"Templates"},{"id":"preferences.templates.list","type":"list","emptyKey":"No templates yet","children":[{"id":"preferences.template.one","type":"row","spacing":"tight","alignment":"start","children":[{"id":"preferences.template.one.name","type":"text","text":"Storyboard rewrite"},{"id":"preferences.template.one.toggle","type":"switch","labelKey":"Enabled","a11yKey":"Enable storyboard rewrite","value":true}]},{"id":"preferences.template.two","type":"row","spacing":"tight","alignment":"start","children":[{"id":"preferences.template.two.name","type":"text","text":"Quick polish"},{"id":"preferences.template.two.toggle","type":"switch","labelKey":"Enabled","a11yKey":"Enable quick polish","value":false}]}]},{"id":"preferences.archive.heading","type":"heading","text":"Archived templates"},{"id":"preferences.archive.list","type":"list","emptyKey":"No archived templates","children":[]},{"id":"preferences.progress","type":"progress","value":0.5}]}"#;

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

const MEDIA_DESCRIPTOR: &str = r#"{"provider":"example-media","models":[{"id":"example-image","mediaType":"image"},{"id":"example-video","mediaType":"video"}]}"#;
const MEDIA_SCHEMAS: &str = r#"{"example-image":{"prompt":{"type":"string"}},"example-video":{"prompt":{"type":"string"}}}"#;
const MEDIA_REMOTE_ID: &str = "task-1";
const MEDIA_EXTRA: &str = "{}";
const MEDIA_BYTES: &str = "fixture-bytes";
const MEDIA_PRICE: &str = r#"{"amount":"1.00","currency":"USD"}"#;
const MEDIA_BALANCE: &str = r#"{"amount":"10.00","currency":"USD"}"#;

const MEDIA_V1_1_STAGED_BYTES: &str = "fixture-v11-bytes";
const MEDIA_V1_1_MIME: &str = "image/png";
const MEDIA_V1_1_URL: &str = "https://media.example.com/fixture";
const MEDIA_V1_1_BAD_RESPONSE: &str = "providers.bad_response";
const MEDIA_V1_1_UNKNOWN_STAGING: &str = "bogus-staging";
const MEDIA_V1_1_CONFIG_REVISION: &str = "config-1";
const MEDIA_V1_1_CONFIG_JSON: &str = "{}";

const MEDIA_V1_1_IMPORTS: &str = r#"  (import "openflow:plugin/host-core@1.1.0" "set-config" (func $set-config (param i32 i32 i32 i32 i32)))
  (import "openflow:plugin/host-http@1.1.0" "send" (func $http-send (param i32 i32 i32 i32 i32 i32 i32 i32 i32 i32)))
  (import "openflow:plugin/host-http@1.1.0" "send-staged" (func $http-send-staged (param i32 i32 i32 i32 i32 i32 i32 i32 i32 i32)))
  (import "openflow:plugin/host-media@1.1.0" "info" (func $media-info (param i32 i32 i32)))
  (import "openflow:plugin/host-media@1.1.0" "read" (func $media-read (param i32 i32 i64 i32 i32)))
  (import "openflow:plugin/host-media@1.1.0" "stage" (func $media-stage (param i32 i32 i32 i32 i32 i32)))
"#;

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
    build_component("interactive-plugin", "wit", &interactive_minimal_wat())
}

pub fn interactive_limits() -> Vec<u8> {
    build_component("interactive-plugin", "wit", &interactive_limits_wat())
}

pub fn interactive_v1_3_minimal() -> Vec<u8> {
    build_component(
        "interactive-plugin",
        "wit/v1_3",
        &interactive_v1_3_minimal_wat(),
    )
}

pub fn interactive_v1_3_missing_lease() -> Vec<u8> {
    build_component(
        "interactive-plugin",
        "wit/v1_3",
        &interactive_v1_3_missing_lease_wat(),
    )
}

pub fn interactive_v1_4_minimal() -> Vec<u8> {
    build_component(
        "interactive-plugin",
        "wit/v1_4",
        &interactive_v1_4_minimal_wat(),
    )
}

pub fn interactive_v1_4_caps() -> Vec<u8> {
    build_component(
        "interactive-plugin",
        "wit/v1_4",
        &interactive_v1_4_caps_wat(InteractiveV1_4Caps::First),
    )
}

pub fn interactive_v1_4_caps_second() -> Vec<u8> {
    build_component(
        "interactive-plugin",
        "wit/v1_4",
        &interactive_v1_4_caps_wat(InteractiveV1_4Caps::Second),
    )
}

pub fn interactive_v1_4_host_assistant_probe() -> Vec<u8> {
    build_component(
        "interactive-plugin",
        "wit/v1_4",
        &interactive_v1_4_host_assistant_probe_wat(),
    )
}

pub fn interactive_v1_4_package(component: &[u8]) -> Vec<u8> {
    match try_package_v1_4(component) {
        Ok(bytes) => bytes,
        Err(error) => {
            logging::error!(error = %error, "failed to build plugin package fixture");
            Vec::new()
        }
    }
}

pub fn interactive_v1_5_package(component: &[u8]) -> Vec<u8> {
    package(INTERACTIVE_V1_5_MANIFEST, component, &[("en", "{}")])
}

pub fn media_minimal() -> Vec<u8> {
    build_component("media-provider-plugin", "wit", &media_minimal_wat())
}

pub fn media_v1_1_minimal() -> Vec<u8> {
    build_media_v1_1(MediaV1_1Behavior::Minimal)
}

pub fn media_v1_1_bounds() -> Vec<u8> {
    build_media_v1_1(MediaV1_1Behavior::Bounds)
}

pub fn media_v1_1_bind_purity() -> Vec<u8> {
    build_media_v1_1(MediaV1_1Behavior::BindPurity)
}

pub fn media_v1_1_media_body() -> Vec<u8> {
    build_media_v1_1(MediaV1_1Behavior::MediaBody)
}

pub fn media_v1_1_send_staged() -> Vec<u8> {
    build_media_v1_1(MediaV1_1Behavior::SendStaged)
}

pub fn media_v1_1_unknown_staged() -> Vec<u8> {
    build_media_v1_1(MediaV1_1Behavior::UnknownStaged)
}

pub fn media_v1_1_failure(code: &str) -> Vec<u8> {
    build_media_v1_1(MediaV1_1Behavior::Failure(code.to_owned()))
}

pub fn media_v1_2_http_slow() -> Vec<u8> {
    media_v1_2(MediaV1_1Behavior::HttpSlow)
}

pub fn media_v1_2_send_staged() -> Vec<u8> {
    media_v1_2(MediaV1_1Behavior::SendStaged)
}

pub fn media_v1_2_staged_failure() -> Vec<u8> {
    media_v1_2(MediaV1_1Behavior::StagedFailure)
}

pub fn media_v1_2_http_resume() -> Vec<u8> {
    media_v1_2(MediaV1_1Behavior::HttpResume)
}

fn media_v1_2(behavior: MediaV1_1Behavior) -> Vec<u8> {
    let wat = media_v1_1_wat(&behavior).replace("@1.1.0", "@1.2.0");
    build_component("media-provider-plugin", "wit/v1_2", &wat)
}

fn build_media_v1_1(behavior: MediaV1_1Behavior) -> Vec<u8> {
    build_component(
        "media-provider-plugin",
        "wit/v1_1",
        &media_v1_1_wat(&behavior),
    )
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

fn try_package_v1_4(component: &[u8]) -> Result<Vec<u8>, String> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644);
    let files: [(&str, &[u8]); 4] = [
        ("plugin.toml", INTERACTIVE_V1_4_MANIFEST.as_bytes()),
        ("plugin.wasm", component),
        ("i18n/en.json", INTERACTIVE_V1_4_LOCALE_EN.as_bytes()),
        (
            "tools/lookup.schema.json",
            INTERACTIVE_V1_4_TOOL_SCHEMA.as_bytes(),
        ),
    ];
    for (name, bytes) in files {
        writer
            .start_file(name, options)
            .map_err(|error| error.to_string())?;
        writer.write_all(bytes).map_err(|error| error.to_string())?;
    }
    let cursor = writer.finish().map_err(|error| error.to_string())?;
    Ok(cursor.into_inner())
}

fn build_component(world: &str, wit_dir: &str, wat: &str) -> Vec<u8> {
    match try_build_component(world, wit_dir, wat) {
        Ok(bytes) => bytes,
        Err(error) => {
            logging::error!(error = %error, "failed to build plugin component fixture");
            Vec::new()
        }
    }
}

fn try_build_component(world: &str, wit_dir: &str, wat: &str) -> Result<Vec<u8>, String> {
    let mut resolve = wit_parser::Resolve::default();
    let wit_path = format!("{}/{wit_dir}", env!("CARGO_MANIFEST_DIR"));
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

fn interactive_v1_3_failure_check() -> String {
    format!(
        r#"    (if (i32.load8_u (i32.const {scratch}))
      (then
        (i32.store8 (i32.const {result}) (i32.const 1))
        (i32.store offset=4 (i32.const {result}) (i32.load offset=4 (i32.const {scratch})))
        (i32.store offset=8 (i32.const {result}) (i32.load offset=8 (i32.const {scratch})))
        (i32.store offset=12 (i32.const {result}) (i32.load offset=12 (i32.const {scratch})))
        (i32.store offset=16 (i32.const {result}) (i32.load offset=16 (i32.const {scratch})))
        (i32.store offset=20 (i32.const {result}) (i32.load offset=20 (i32.const {scratch})))
        (return (i32.const {result}))))
"#,
        scratch = SCRATCH,
        result = RESULT,
    )
}

fn interactive_v1_3_exports(
    event: StringReference,
    activate: &str,
    render: &str,
    invoke: &str,
) -> String {
    format!(
        r#"  (func (export "openflow:plugin/guest-lifecycle@1.3.0#activate") (result i32)
{activate})
  (func (export "openflow:plugin/guest-lifecycle@1.3.0#deactivate"))
  (func (export "openflow:plugin/guest-lifecycle@1.3.0#on-host-event") (param i32 i32 i32 i32 i32 i32 i64) (result i32)
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-ui@1.3.0#render-settings") (result i32)
{render})
  (func (export "openflow:plugin/guest-ui@1.3.0#on-settings-event") (param i32 i32) (result i32)
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {string_pointer}) (i32.const {event_pointer}))
    (i32.store (i32.const {string_length}) (i32.const {event_length}))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-node-actions@1.3.0#invoke")
    (param $action_pointer i32) (param $action_length i32)
    (param $node_pointer i32) (param $node_length i32)
    (param $media_type i32) (result i32)
{invoke})
"#,
        result = RESULT,
        string_pointer = RESULT + 4,
        string_length = RESULT + 8,
        event_pointer = event.pointer,
        event_length = event.length,
    )
}

fn interactive_v1_3_layout() -> (DataLayout, StringReference, StringReference) {
    let mut layout = DataLayout::new();
    let settings = layout.add(INTERACTIVE_SETTINGS_TREE);
    let event = layout.add(INTERACTIVE_EVENT_TREE);
    (layout, settings, event)
}

fn interactive_v1_3_minimal_wat() -> String {
    let (mut layout, settings, event) = interactive_v1_3_layout();
    let status = layout.add("example.running");
    let revision = layout.add("rev-1");
    let prompt = layout.add("enhanced prompt");
    let key = layout.add("template.one");
    let value = layout.add("value");
    let prefix = layout.add("template.");
    let imports = r#"  (import "openflow:plugin/host-node@1.3.0" "read-input" (func $read-input (param i32 i32 i32)))
  (import "openflow:plugin/host-node@1.3.0" "read-prompt-source" (func $read-prompt-source (param i32 i32 i32)))
  (import "openflow:plugin/host-node@1.3.0" "write-prompt" (func $write-prompt (param i32 i32 i32 i32 i32 i32 i32)))
  (import "openflow:plugin/host-node@1.3.0" "set-status" (func $set-status (param i32 i32 i32 i32 i32 i32)))
  (import "openflow:plugin/host-node@1.3.0" "clear-status" (func $clear-status (param i32 i32 i32)))
  (import "openflow:plugin/host-kv@1.3.0" "get" (func $kv-get (param i32 i32 i32)))
  (import "openflow:plugin/host-kv@1.3.0" "set" (func $kv-set (param i32 i32 i32 i32 i32)))
  (import "openflow:plugin/host-kv@1.3.0" "delete" (func $kv-delete (param i32 i32 i32)))
  (import "openflow:plugin/host-kv@1.3.0" "list" (func $kv-list (param i32 i32 i32)))
"#;
    let check = interactive_v1_3_failure_check();
    let activate = format!(
        "    (i32.store8 (i32.const {result}) (i32.const 0))\n    (i32.const {result})",
        result = RESULT
    );
    let render = format!(
        r#"    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {string_pointer}) (i32.const {settings_pointer}))
    (i32.store (i32.const {string_length}) (i32.const {settings_length}))
    (i32.const {result})"#,
        result = RESULT,
        string_pointer = RESULT + 4,
        string_length = RESULT + 8,
        settings_pointer = settings.pointer,
        settings_length = settings.length,
    );
    let invoke = format!(
        r#"    (call $read-input (local.get $node_pointer) (local.get $node_length) (i32.const {scratch}))
{check}    (call $read-prompt-source (local.get $node_pointer) (local.get $node_length) (i32.const {scratch}))
{check}    (call $set-status
      (local.get $node_pointer) (local.get $node_length)
      (i32.const {status_pointer}) (i32.const {status_length})
      (i32.const 1)
      (i32.const {scratch}))
{check}    (call $write-prompt
      (local.get $node_pointer) (local.get $node_length)
      (i32.const {revision_pointer}) (i32.const {revision_length})
      (i32.const {prompt_pointer}) (i32.const {prompt_length})
      (i32.const {scratch}))
{check}    (call $clear-status (local.get $node_pointer) (local.get $node_length) (i32.const {scratch}))
{check}    (call $kv-get (i32.const {key_pointer}) (i32.const {key_length}) (i32.const {scratch}))
{check}    (call $kv-set
      (i32.const {key_pointer}) (i32.const {key_length})
      (i32.const {value_pointer}) (i32.const {value_length})
      (i32.const {scratch}))
{check}    (call $kv-delete (i32.const {key_pointer}) (i32.const {key_length}) (i32.const {scratch}))
{check}    (call $kv-list (i32.const {prefix_pointer}) (i32.const {prefix_length}) (i32.const {scratch}))
{check}    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result})"#,
        scratch = SCRATCH,
        result = RESULT,
        check = check,
        status_pointer = status.pointer,
        status_length = status.length,
        revision_pointer = revision.pointer,
        revision_length = revision.length,
        prompt_pointer = prompt.pointer,
        prompt_length = prompt.length,
        key_pointer = key.pointer,
        key_length = key.length,
        value_pointer = value.pointer,
        value_length = value.length,
        prefix_pointer = prefix.pointer,
        prefix_length = prefix.length,
    );
    let exports = interactive_v1_3_exports(event, &activate, &render, &invoke);
    assemble(imports, layout, &exports)
}

fn interactive_v1_3_missing_lease_wat() -> String {
    let (mut layout, settings, event) = interactive_v1_3_layout();
    let missing = layout.add("missing-lease");
    let imports = r#"  (import "openflow:plugin/host-node@1.3.0" "read-prompt-source" (func $read-prompt-source (param i32 i32 i32)))
"#;
    let check = interactive_v1_3_failure_check();
    let activate = format!(
        "    (i32.store8 (i32.const {result}) (i32.const 0))\n    (i32.const {result})",
        result = RESULT
    );
    let render = format!(
        r#"    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {string_pointer}) (i32.const {settings_pointer}))
    (i32.store (i32.const {string_length}) (i32.const {settings_length}))
    (i32.const {result})"#,
        result = RESULT,
        string_pointer = RESULT + 4,
        string_length = RESULT + 8,
        settings_pointer = settings.pointer,
        settings_length = settings.length,
    );
    let invoke = format!(
        r#"    (call $read-prompt-source
      (i32.const {missing_pointer}) (i32.const {missing_length})
      (i32.const {scratch}))
{check}    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result})"#,
        scratch = SCRATCH,
        result = RESULT,
        check = check,
        missing_pointer = missing.pointer,
        missing_length = missing.length,
    );
    let exports = interactive_v1_3_exports(event, &activate, &render, &invoke);
    assemble(imports, layout, &exports)
}

#[expect(
    clippy::too_many_arguments,
    reason = "fixture builder composes one body per exported function"
)]
fn interactive_v1_4_exports(
    activate: &str,
    render: &str,
    on_settings: &str,
    invoke: &str,
    prompt_sections: &str,
    before_turn: &str,
    after_assistant: &str,
    invoke_tool: &str,
    run_command: &str,
) -> String {
    format!(
        r#"  (func (export "openflow:plugin/guest-lifecycle@1.4.0#activate") (result i32)
{activate})
  (func (export "openflow:plugin/guest-lifecycle@1.4.0#deactivate"))
  (func (export "openflow:plugin/guest-lifecycle@1.4.0#on-host-event") (param i32 i32 i32 i32 i32 i32 i64) (result i32)
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result}))
  (func (export "openflow:plugin/guest-ui@1.4.0#render-settings") (result i32)
{render})
  (func (export "openflow:plugin/guest-ui@1.4.0#on-settings-event") (param i32 i32) (result i32)
{on_settings})
  (func (export "openflow:plugin/guest-node-actions@1.4.0#invoke")
    (param $action_pointer i32) (param $action_length i32)
    (param $node_pointer i32) (param $node_length i32)
    (param $media_type i32) (result i32)
{invoke})
  (func (export "openflow:plugin/guest-assistant@1.4.0#prompt-sections")
    (param i32 i32 i32 i32 i32 i32 i64 i32 i32 i32 i32) (result i32)
{prompt_sections})
  (func (export "openflow:plugin/guest-assistant@1.4.0#before-turn")
    (param i32 i32 i32 i32 i32 i32 i32 i32 i32 i32) (result i32)
{before_turn})
  (func (export "openflow:plugin/guest-assistant@1.4.0#after-assistant")
    (param i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32) (result i32)
{after_assistant})
  (func (export "openflow:plugin/guest-assistant@1.4.0#invoke-tool")
    (param i32 i32 i32 i32) (result i32)
{invoke_tool})
  (func (export "openflow:plugin/guest-assistant@1.4.0#run-command")
    (param i32 i32 i32 i32 i32 i32) (result i32)
{run_command})
"#,
        result = RESULT,
    )
}

fn interactive_v1_4_layout() -> (DataLayout, StringReference, StringReference) {
    let mut layout = DataLayout::new();
    let settings = layout.add(INTERACTIVE_SETTINGS_TREE);
    let event = layout.add(INTERACTIVE_EVENT_TREE);
    (layout, settings, event)
}

fn interactive_v1_4_result_function(
    decision_tag: u32,
    text: &StringReference,
    result: u32,
) -> String {
    format!(
        r#"    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store8 (i32.const {r1}) (i32.const {decision_tag}))
    (i32.store (i32.const {r2}) (i32.const {text_pointer}))
    (i32.store (i32.const {r3}) (i32.const {text_length}))
    (i32.const {result})"#,
        result = result,
        r1 = result + 4,
        r2 = result + 8,
        r3 = result + 12,
        text_pointer = text.pointer,
        text_length = text.length,
    )
}

fn interactive_v1_4_minimal_wat() -> String {
    let (mut layout, settings, event) = interactive_v1_4_layout();
    let activated_key = layout.add("activated");
    let activated_value = layout.add("1");
    let section_name = layout.add("greeting");
    let section_text = layout.add("helper prompt");
    let rewrite_text = layout.add("rewritten text");
    let context_text = layout.add("extra context");
    let tool_text = layout.add("tool result");
    let toast_text = layout.add("done");
    let imports = r#"  (import "openflow:plugin/host-kv@1.4.0" "set" (func $kv-set (param i32 i32 i32 i32 i32)))
"#;
    let activate = format!(
        r#"    (call $kv-set
      (i32.const {key_pointer}) (i32.const {key_length})
      (i32.const {value_pointer}) (i32.const {value_length})
      (i32.const {scratch}))
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result})"#,
        key_pointer = activated_key.pointer,
        key_length = activated_key.length,
        value_pointer = activated_value.pointer,
        value_length = activated_value.length,
        scratch = SCRATCH,
        result = RESULT,
    );
    let render = format!(
        r#"    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {string_pointer}) (i32.const {settings_pointer}))
    (i32.store (i32.const {string_length}) (i32.const {settings_length}))
    (i32.const {result})"#,
        result = RESULT,
        string_pointer = RESULT + 4,
        string_length = RESULT + 8,
        settings_pointer = settings.pointer,
        settings_length = settings.length,
    );
    let on_settings = format!(
        r#"    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {string_pointer}) (i32.const {event_pointer}))
    (i32.store (i32.const {string_length}) (i32.const {event_length}))
    (i32.const {result})"#,
        result = RESULT,
        string_pointer = RESULT + 4,
        string_length = RESULT + 8,
        event_pointer = event.pointer,
        event_length = event.length,
    );
    let invoke = format!(
        r#"    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result})"#,
        result = RESULT,
    );
    let prompt_sections = format!(
        r#"    (i32.store (i32.const {entry}) (i32.const {name_pointer}))
    (i32.store (i32.const {entry1}) (i32.const {name_length}))
    (i32.store8 (i32.const {entry2}) (i32.const 1))
    (i32.store (i32.const {entry3}) (i32.const 7))
    (i32.store (i32.const {entry4}) (i32.const {text_pointer}))
    (i32.store (i32.const {entry5}) (i32.const {text_length}))
    (i32.store8 (i32.const {entry6}) (i32.const 1))
    (i32.store8 (i32.const {entry7}) (i32.const 0))
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {r1}) (i32.const {entry}))
    (i32.store (i32.const {r2}) (i32.const 1))
    (i32.const {result})"#,
        entry = ARTIFACT,
        entry1 = ARTIFACT + 4,
        entry2 = ARTIFACT + 8,
        entry3 = ARTIFACT + 12,
        entry4 = ARTIFACT + 16,
        entry5 = ARTIFACT + 20,
        entry6 = ARTIFACT + 24,
        entry7 = ARTIFACT + 25,
        result = RESULT,
        r1 = RESULT + 4,
        r2 = RESULT + 8,
        name_pointer = section_name.pointer,
        name_length = section_name.length,
        text_pointer = section_text.pointer,
        text_length = section_text.length,
    );
    let before_turn = interactive_v1_4_result_function(1, &rewrite_text, RESULT);
    let after_assistant = interactive_v1_4_result_function(1, &context_text, RESULT);
    let invoke_tool = format!(
        r#"    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {r1}) (i32.const {text_pointer}))
    (i32.store (i32.const {r2}) (i32.const {text_length}))
    (i32.store8 (i32.const {r3}) (i32.const 0))
    (i32.const {result})"#,
        result = RESULT,
        r1 = RESULT + 4,
        r2 = RESULT + 8,
        r3 = RESULT + 12,
        text_pointer = tool_text.pointer,
        text_length = tool_text.length,
    );
    let run_command = interactive_v1_4_result_function(2, &toast_text, RESULT);
    let exports = interactive_v1_4_exports(
        &activate,
        &render,
        &on_settings,
        &invoke,
        &prompt_sections,
        &before_turn,
        &after_assistant,
        &invoke_tool,
        &run_command,
    );
    assemble(imports, layout, &exports)
}

#[derive(Clone, Copy)]
enum InteractiveV1_4Caps {
    First,
    Second,
}

fn interactive_v1_4_caps_wat(caps: InteractiveV1_4Caps) -> String {
    let (mut layout, settings, event) = interactive_v1_4_layout();
    let section_name = match caps {
        InteractiveV1_4Caps::First => layout.add(&"n".repeat(65)),
        InteractiveV1_4Caps::Second => layout.add("ok"),
    };
    let section_text = layout.add("section");
    let section_entry = ARTIFACT;
    let imports = "";
    let activate = format!(
        r#"    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result})"#,
        result = RESULT,
    );
    let render = format!(
        r#"    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {string_pointer}) (i32.const {settings_pointer}))
    (i32.store (i32.const {string_length}) (i32.const {settings_length}))
    (i32.const {result})"#,
        result = RESULT,
        string_pointer = RESULT + 4,
        string_length = RESULT + 8,
        settings_pointer = settings.pointer,
        settings_length = settings.length,
    );
    let on_settings = format!(
        r#"    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {string_pointer}) (i32.const {event_pointer}))
    (i32.store (i32.const {string_length}) (i32.const {event_length}))
    (i32.const {result})"#,
        result = RESULT,
        string_pointer = RESULT + 4,
        string_length = RESULT + 8,
        event_pointer = event.pointer,
        event_length = event.length,
    );
    let invoke = format!(
        r#"    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result})"#,
        result = RESULT,
    );
    let prompt_sections = format!(
        r#"    (i32.store (i32.const {entry}) (i32.const {name_pointer}))
    (i32.store (i32.const {entry1}) (i32.const {name_length}))
    (i32.store8 (i32.const {entry2}) (i32.const 0))
    (i32.store (i32.const {entry3}) (i32.const 0))
    (i32.store (i32.const {entry4}) (i32.const {text_pointer}))
    (i32.store (i32.const {entry5}) (i32.const {text_length}))
    (i32.store8 (i32.const {entry6}) (i32.const 0))
    (i32.store8 (i32.const {entry7}) (i32.const 0))
    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {r1}) (i32.const {entry}))
    (i32.store (i32.const {r2}) (i32.const 1))
    (i32.const {result})"#,
        entry = section_entry,
        entry1 = section_entry + 4,
        entry2 = section_entry + 8,
        entry3 = section_entry + 12,
        entry4 = section_entry + 16,
        entry5 = section_entry + 20,
        entry6 = section_entry + 24,
        entry7 = section_entry + 25,
        result = RESULT,
        r1 = RESULT + 4,
        r2 = RESULT + 8,
        name_pointer = section_name.pointer,
        name_length = section_name.length,
        text_pointer = section_text.pointer,
        text_length = section_text.length,
    );
    let (before_turn, after_assistant, invoke_tool, run_command) = match caps {
        InteractiveV1_4Caps::First => {
            let long_rewrite = layout.add(&"w".repeat(100_001));
            let long_context = layout.add(&"c".repeat(8193));
            let long_tool = layout.add(&"t".repeat(70_000));
            let long_insert = layout.add(&"i".repeat(100_001));
            let before_turn = interactive_v1_4_result_function(1, &long_rewrite, RESULT);
            let after_assistant = interactive_v1_4_result_function(1, &long_context, RESULT);
            let invoke_tool = format!(
                r#"    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {r1}) (i32.const {text_pointer}))
    (i32.store (i32.const {r2}) (i32.const {text_length}))
    (i32.store8 (i32.const {r3}) (i32.const 0))
    (i32.const {result})"#,
                result = RESULT,
                r1 = RESULT + 4,
                r2 = RESULT + 8,
                r3 = RESULT + 12,
                text_pointer = long_tool.pointer,
                text_length = long_tool.length,
            );
            let run_command = interactive_v1_4_result_function(1, &long_insert, RESULT);
            (before_turn, after_assistant, invoke_tool, run_command)
        }
        InteractiveV1_4Caps::Second => {
            let long_reject = layout.add(&"r".repeat(501));
            let long_toast = layout.add(&"o".repeat(201));
            let before_turn = interactive_v1_4_result_function(2, &long_reject, RESULT);
            let after_assistant = format!(
                r#"    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store8 (i32.const {r1}) (i32.const 0))
    (i32.const {result})"#,
                result = RESULT,
                r1 = RESULT + 4,
            );
            let invoke_tool = format!(
                r#"    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {r1}) (i32.const {text_pointer}))
    (i32.store (i32.const {r2}) (i32.const {text_length}))
    (i32.store8 (i32.const {r3}) (i32.const 0))
    (i32.const {result})"#,
                result = RESULT,
                r1 = RESULT + 4,
                r2 = RESULT + 8,
                r3 = RESULT + 12,
                text_pointer = section_text.pointer,
                text_length = section_text.length,
            );
            let run_command = interactive_v1_4_result_function(2, &long_toast, RESULT);
            (before_turn, after_assistant, invoke_tool, run_command)
        }
    };
    let exports = interactive_v1_4_exports(
        &activate,
        &render,
        &on_settings,
        &invoke,
        &prompt_sections,
        &before_turn,
        &after_assistant,
        &invoke_tool,
        &run_command,
    );
    assemble(imports, layout, &exports)
}

fn interactive_v1_4_host_assistant_probe_wat() -> String {
    let (mut layout, settings, event) = interactive_v1_4_layout();
    let revision = layout.add("rev-1");
    let config = layout.add("{}");
    let node = layout.add("node-token");
    let tool_text = layout.add("ok");
    let imports = r#"  (import "openflow:plugin/host-assistant@1.4.0" "sections-changed" (func $sections-changed (param i32)))
  (import "openflow:plugin/host-assistant@1.4.0" "contribution-states" (func $contribution-states (param i32)))
  (import "openflow:plugin/host-assistant@1.4.0" "set-contributions" (func $set-contributions (param i32 i32 i32 i32)))
  (import "openflow:plugin/host-core@1.4.0" "set-config" (func $set-config (param i32 i32 i32 i32 i32)))
  (import "openflow:plugin/host-node@1.4.0" "read-input" (func $read-input (param i32 i32 i32)))
"#;
    let check = interactive_v1_3_failure_check();
    let activate = format!(
        r#"    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result})"#,
        result = RESULT,
    );
    let render = format!(
        r#"    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {string_pointer}) (i32.const {settings_pointer}))
    (i32.store (i32.const {string_length}) (i32.const {settings_length}))
    (i32.const {result})"#,
        result = RESULT,
        string_pointer = RESULT + 4,
        string_length = RESULT + 8,
        settings_pointer = settings.pointer,
        settings_length = settings.length,
    );
    let on_settings = format!(
        r#"    (i32.store8 (i32.const 1500) (i32.const 0))
    (call $set-contributions
      (i32.const 1500) (i32.const 1)
      (i32.const 1)
      (i32.const {scratch}))
{check}    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {r1}) (i32.const {event_pointer}))
    (i32.store (i32.const {r2}) (i32.const {event_length}))
    (i32.const {result})"#,
        check = check.as_str(),
        scratch = SCRATCH,
        result = RESULT,
        r1 = RESULT + 4,
        r2 = RESULT + 8,
        event_pointer = event.pointer,
        event_length = event.length,
    );
    let invoke = format!(
        r#"    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.const {result})"#,
        result = RESULT,
    );
    let prompt_sections = format!(
        r#"    (call $sections-changed (i32.const {scratch}))
{check}    (call $contribution-states (i32.const {scratch}))
{check}    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {r1}) (i32.const 0))
    (i32.store (i32.const {r2}) (i32.const 0))
    (i32.const {result})"#,
        check = check.as_str(),
        scratch = SCRATCH,
        result = RESULT,
        r1 = RESULT + 4,
        r2 = RESULT + 8,
    );
    let before_turn = format!(
        r#"    (call $set-config
      (i32.const {revision_pointer}) (i32.const {revision_length})
      (i32.const {config_pointer}) (i32.const {config_length})
      (i32.const {scratch}))
{check}    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store8 (i32.const {r1}) (i32.const 0))
    (i32.const {result})"#,
        check = check.as_str(),
        scratch = SCRATCH,
        result = RESULT,
        r1 = RESULT + 4,
        revision_pointer = revision.pointer,
        revision_length = revision.length,
        config_pointer = config.pointer,
        config_length = config.length,
    );
    let after_assistant = format!(
        r#"    (call $read-input
      (i32.const {node_pointer}) (i32.const {node_length})
      (i32.const {scratch}))
{check}    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store8 (i32.const {r1}) (i32.const 0))
    (i32.const {result})"#,
        check = check.as_str(),
        scratch = SCRATCH,
        result = RESULT,
        r1 = RESULT + 4,
        node_pointer = node.pointer,
        node_length = node.length,
    );
    let invoke_tool = format!(
        r#"    (i32.store8 (i32.const 1500) (i32.const 0))
    (call $set-contributions
      (i32.const 1500) (i32.const 1)
      (i32.const 1)
      (i32.const {scratch}))
{check}    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store (i32.const {r1}) (i32.const {text_pointer}))
    (i32.store (i32.const {r2}) (i32.const {text_length}))
    (i32.store8 (i32.const {r3}) (i32.const 0))
    (i32.const {result})"#,
        check = check.as_str(),
        scratch = SCRATCH,
        result = RESULT,
        r1 = RESULT + 4,
        r2 = RESULT + 8,
        r3 = RESULT + 12,
        text_pointer = tool_text.pointer,
        text_length = tool_text.length,
    );
    let run_command = format!(
        r#"    (i32.store8 (i32.const 1500) (i32.const 0))
    (call $set-contributions
      (i32.const 1500) (i32.const 1)
      (i32.const 1)
      (i32.const {scratch}))
{check}    (i32.store8 (i32.const {result}) (i32.const 0))
    (i32.store8 (i32.const {r1}) (i32.const 0))
    (i32.const {result})"#,
        check = check.as_str(),
        scratch = SCRATCH,
        result = RESULT,
        r1 = RESULT + 4,
    );
    let exports = interactive_v1_4_exports(
        &activate,
        &render,
        &on_settings,
        &invoke,
        &prompt_sections,
        &before_turn,
        &after_assistant,
        &invoke_tool,
        &run_command,
    );
    assemble(imports, layout, &exports)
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

enum MediaV1_1Behavior {
    Minimal,
    Bounds,
    BindPurity,
    MediaBody,
    SendStaged,
    StagedFailure,
    UnknownStaged,
    HttpSlow,
    HttpResume,
    Failure(String),
}

const MEDIA_V1_1_CATALOG_BIND: &str = r#"    (i32.store8 (global.get $result) (i32.const 0))
    (i32.store offset=4 (global.get $result) (global.get $descriptor))
    (i32.store offset=8 (global.get $result) (global.get $descriptor_length))
    (i32.store offset=12 (global.get $result) (global.get $schemas))
    (i32.store offset=16 (global.get $result) (global.get $schemas_length))
    (i32.store offset=20 (global.get $result) (i32.const 0))
    (i32.store offset=24 (global.get $result) (i32.const 0))
    (global.get $result)"#;

const MEDIA_V1_1_PENDING_GENERATE: &str = r#"    (i32.store8 (global.get $result) (i32.const 0))
    (i32.store8 offset=4 (global.get $result) (i32.const 0))
    (i32.store8 offset=8 (global.get $result) (i32.const 1))
    (i32.store offset=12 (global.get $result) (global.get $remote))
    (i32.store offset=16 (global.get $result) (global.get $remote_length))
    (i32.store offset=20 (global.get $result) (global.get $extra))
    (i32.store offset=24 (global.get $result) (global.get $extra_length))
    (global.get $result)"#;

const MEDIA_V1_1_FAILURE_GENERATE: &str =
    r#"    (return (call $fail (global.get $failure_code) (global.get $failure_code_length)))"#;

const MEDIA_V1_1_BIND_PURITY: &str = r#"    (call $http-send
      (i32.const 0)
      (global.get $url) (global.get $url_length)
      (i32.const 0) (i32.const 0)
      (i32.const 0) (i32.const 0) (i32.const 0)
      (i32.const 0)
      (global.get $scratch))
    (if (i32.eqz (i32.load8_u (global.get $scratch)))
      (then (return (call $fail (global.get $bad) (global.get $bad_length)))))
    (call $media-stage
      (i32.const 0)
      (global.get $mime) (global.get $mime_length)
      (global.get $bytes) (global.get $bytes_length)
      (global.get $scratch))
    (if (i32.eqz (i32.load8_u (global.get $scratch)))
      (then (return (call $fail (global.get $bad) (global.get $bad_length)))))
    (call $set-config
      (global.get $revision) (global.get $revision_length)
      (global.get $config) (global.get $config_length)
      (global.get $scratch))
    (if (i32.eqz (i32.load8_u (global.get $scratch)))
      (then (return (call $fail (global.get $bad) (global.get $bad_length)))))
"#;

const MEDIA_V1_1_BOUNDS_GENERATE: &str = r#"    (local $token_pointer i32)
    (local $token_length i32)
    (local.set $token_pointer (i32.load offset=8 (local.get 12)))
    (local.set $token_length (i32.load offset=12 (local.get 12)))
    (call $media-info
      (local.get $token_pointer) (local.get $token_length)
      (global.get $scratch))
    (if (i32.ne (i32.load8_u (global.get $scratch)) (i32.const 0))
      (then (return (call $fail (global.get $bad) (global.get $bad_length)))))
    (call $media-read
      (local.get $token_pointer) (local.get $token_length)
      (i64.const 0) (i32.const 5242880)
      (global.get $scratch))
    (if (i32.ne (i32.load8_u (global.get $scratch)) (i32.const 0))
      (then (return (call $fail (global.get $bad) (global.get $bad_length)))))
    (if (i32.ne (i32.load offset=8 (global.get $scratch)) (i32.const 4194304))
      (then (return (call $fail (global.get $bad) (global.get $bad_length)))))
    (call $media-read
      (local.get $token_pointer) (local.get $token_length)
      (i64.const 5242879) (i32.const 2)
      (global.get $scratch))
    (if (i32.eqz (i32.load8_u (global.get $scratch)))
      (then (return (call $fail (global.get $bad) (global.get $bad_length)))))
"#;

const MEDIA_V1_1_BODY_GENERATE: &str = r#"    (local $token_pointer i32)
    (local $token_length i32)
    (local.set $token_pointer (i32.load offset=8 (local.get 12)))
    (local.set $token_length (i32.load offset=12 (local.get 12)))
    (call $http-send
      (i32.const 0)
      (global.get $url) (global.get $url_length)
      (i32.const 0) (i32.const 0)
      (i32.const 3)
      (local.get $token_pointer) (local.get $token_length)
      (i32.const 0)
      (global.get $scratch))
    (if (i32.ne (i32.load8_u (global.get $scratch)) (i32.const 0))
      (then (return (call $fail (global.get $bad) (global.get $bad_length)))))
"#;

const MEDIA_V1_1_HTTP_GENERATE: &str = r#"    (call $http-send
      (i32.const 0)
      (i32.const 0) (i32.const 0)
      (i32.const 0) (i32.const 0)
      (i32.const 0)
      (i32.const 0) (i32.const 0)
      (i32.const 0)
      (global.get $scratch))
    (if (i32.ne (i32.load8_u (global.get $scratch)) (i32.const 0))
      (then (return (call $fail (global.get $bad) (global.get $bad_length)))))
"#;

const MEDIA_V1_1_WAITING_RESUME: &str = r#"    (if (i32.eqz (global.get $resume_count))
      (then
        (global.set $resume_count (i32.const 1))
        (i32.store8 (global.get $result) (i32.const 0))
        (i32.store8 offset=4 (global.get $result) (i32.const 0))
        (i32.store8 offset=8 (global.get $result) (i32.const 0))
        (i32.store offset=12 (global.get $result) (i32.const 0))
        (return (global.get $result))))
"#;

const MEDIA_V1_1_STAGED_RESUME: &str = r#"    (call $media-stage
      (i32.const 0)
      (global.get $mime) (global.get $mime_length)
      (global.get $bytes) (global.get $bytes_length)
      (global.get $scratch))
    (if (i32.ne (i32.load8_u (global.get $scratch)) (i32.const 0))
      (then (return (call $fail (global.get $bad) (global.get $bad_length)))))
    (i32.store8 (global.get $artifact) (i32.const 2))
    (i32.store offset=8 (global.get $artifact) (i32.load offset=4 (global.get $scratch)))
    (i32.store offset=12 (global.get $artifact) (i32.load offset=8 (global.get $scratch)))
"#;

const MEDIA_V1_1_SEND_STAGED_RESUME: &str = r#"    (call $http-send-staged
      (i32.const 0)
      (global.get $url) (global.get $url_length)
      (i32.const 0) (i32.const 0)
      (i32.const 0) (i32.const 0) (i32.const 0)
      (i32.const 0)
      (global.get $scratch))
    (if (i32.ne (i32.load8_u (global.get $scratch)) (i32.const 0))
      (then (return (call $fail (global.get $bad) (global.get $bad_length)))))
    (i32.store8 (global.get $artifact) (i32.const 2))
    (i32.store offset=8 (global.get $artifact) (i32.load offset=20 (global.get $scratch)))
    (i32.store offset=12 (global.get $artifact) (i32.load offset=24 (global.get $scratch)))
"#;

const MEDIA_V1_1_UNKNOWN_RESUME: &str = r#"    (i32.store8 (global.get $artifact) (i32.const 2))
    (i32.store offset=8 (global.get $artifact) (global.get $unknown))
    (i32.store offset=12 (global.get $artifact) (global.get $unknown_length))
"#;

const MEDIA_V1_1_STAGED_FAILURE_RESUME: &str = r#"    (call $http-send-staged
      (i32.const 0)
      (global.get $url) (global.get $url_length)
      (i32.const 0) (i32.const 0)
      (i32.const 0) (i32.const 0) (i32.const 0)
      (i32.const 0)
      (global.get $scratch))
    (if (i32.ne (i32.load8_u (global.get $scratch)) (i32.const 0))
      (then
        (i32.store8 (global.get $result) (i32.const 1))
        (i32.store offset=4 (global.get $result) (i32.load offset=4 (global.get $scratch)))
        (i32.store offset=8 (global.get $result) (i32.load offset=8 (global.get $scratch)))
        (i32.store offset=12 (global.get $result) (i32.load offset=12 (global.get $scratch)))
        (i32.store offset=16 (global.get $result) (i32.load offset=16 (global.get $scratch)))
        (i32.store offset=20 (global.get $result) (i32.load offset=20 (global.get $scratch)))
        (return (global.get $result))))
    (i32.store8 (global.get $artifact) (i32.const 2))
    (i32.store offset=8 (global.get $artifact) (i32.load offset=20 (global.get $scratch)))
    (i32.store offset=12 (global.get $artifact) (i32.load offset=24 (global.get $scratch)))
"#;

const MEDIA_V1_1_HTTP_RESUME: &str = r#"    (call $http-send
      (i32.const 0)
      (global.get $url) (global.get $url_length)
      (i32.const 0) (i32.const 0)
      (i32.const 0)
      (i32.const 0) (i32.const 0)
      (i32.const 0)
      (global.get $scratch))
    (if (i32.ne (i32.load8_u (global.get $scratch)) (i32.const 0))
      (then
        (i32.store8 (global.get $result) (i32.const 1))
        (i32.store offset=4 (global.get $result) (i32.load offset=4 (global.get $scratch)))
        (i32.store offset=8 (global.get $result) (i32.load offset=8 (global.get $scratch)))
        (i32.store offset=12 (global.get $result) (i32.load offset=12 (global.get $scratch)))
        (i32.store offset=16 (global.get $result) (i32.load offset=16 (global.get $scratch)))
        (i32.store offset=20 (global.get $result) (i32.load offset=20 (global.get $scratch)))
        (return (global.get $result))))
    (i32.store8 (global.get $result) (i32.const 0))
    (i32.store8 offset=4 (global.get $result) (i32.const 0))
    (i32.store8 offset=8 (global.get $result) (i32.const 0))
    (i32.store offset=12 (global.get $result) (i32.const 0))
    (return (global.get $result))
"#;

const MEDIA_V1_1_COMPLETED_RESUME: &str = r#"    (i32.store8 (global.get $result) (i32.const 0))
    (i32.store8 offset=4 (global.get $result) (i32.const 1))
    (i32.store offset=8 (global.get $result) (global.get $artifact))
    (i32.store offset=12 (global.get $result) (i32.const 1))
    (global.get $result)"#;

fn media_v1_1_wat(behavior: &MediaV1_1Behavior) -> String {
    let mut layout = DataLayout::new();
    let descriptor = layout.add(MEDIA_DESCRIPTOR);
    let schemas = layout.add(MEDIA_SCHEMAS);
    let remote = layout.add(MEDIA_REMOTE_ID);
    let extra = layout.add(MEDIA_EXTRA);
    let bytes = layout.add(MEDIA_V1_1_STAGED_BYTES);
    let price = layout.add(MEDIA_PRICE);
    let balance = layout.add(MEDIA_BALANCE);
    let mime = layout.add(MEDIA_V1_1_MIME);
    let url = layout.add(MEDIA_V1_1_URL);
    let bad = layout.add(MEDIA_V1_1_BAD_RESPONSE);
    let unknown = layout.add(MEDIA_V1_1_UNKNOWN_STAGING);
    let revision = layout.add(MEDIA_V1_1_CONFIG_REVISION);
    let config = layout.add(MEDIA_V1_1_CONFIG_JSON);
    let failure = match behavior {
        MediaV1_1Behavior::Failure(code) => layout.add(code),
        _ => layout.add(MEDIA_V1_1_BAD_RESPONSE),
    };
    let bind_prefix = match behavior {
        MediaV1_1Behavior::BindPurity => MEDIA_V1_1_BIND_PURITY,
        _ => "",
    };
    let generate_body = match behavior {
        MediaV1_1Behavior::Bounds => {
            format!("{MEDIA_V1_1_BOUNDS_GENERATE}{MEDIA_V1_1_PENDING_GENERATE}")
        }
        MediaV1_1Behavior::MediaBody => {
            format!("{MEDIA_V1_1_BODY_GENERATE}{MEDIA_V1_1_PENDING_GENERATE}")
        }
        MediaV1_1Behavior::HttpSlow => {
            format!("{MEDIA_V1_1_HTTP_GENERATE}{MEDIA_V1_1_PENDING_GENERATE}")
        }
        MediaV1_1Behavior::Failure(_) => MEDIA_V1_1_FAILURE_GENERATE.to_owned(),
        MediaV1_1Behavior::Minimal
        | MediaV1_1Behavior::BindPurity
        | MediaV1_1Behavior::SendStaged
        | MediaV1_1Behavior::StagedFailure
        | MediaV1_1Behavior::HttpResume
        | MediaV1_1Behavior::UnknownStaged => MEDIA_V1_1_PENDING_GENERATE.to_owned(),
    };
    let resume_body = match behavior {
        MediaV1_1Behavior::Minimal | MediaV1_1Behavior::Bounds | MediaV1_1Behavior::MediaBody => {
            MEDIA_V1_1_STAGED_RESUME
        }
        MediaV1_1Behavior::BindPurity => MEDIA_V1_1_STAGED_RESUME,
        MediaV1_1Behavior::SendStaged => MEDIA_V1_1_SEND_STAGED_RESUME,
        MediaV1_1Behavior::StagedFailure => MEDIA_V1_1_STAGED_FAILURE_RESUME,
        MediaV1_1Behavior::HttpResume => MEDIA_V1_1_HTTP_RESUME,
        MediaV1_1Behavior::UnknownStaged | MediaV1_1Behavior::Failure(_) => {
            MEDIA_V1_1_UNKNOWN_RESUME
        }
        MediaV1_1Behavior::HttpSlow => MEDIA_V1_1_UNKNOWN_RESUME,
    };
    let (data, heap) = layout.finish();
    let pages = ((heap as usize) / 65536 + 2).max(4);
    let globals = format!(
        r#"  (global $result i32 (i32.const {result}))
  (global $scratch i32 (i32.const {scratch}))
  (global $artifact i32 (i32.const {artifact}))
  (global $resume_count (mut i32) (i32.const 0))
  (global $descriptor i32 (i32.const {descriptor}))
  (global $descriptor_length i32 (i32.const {descriptor_length}))
  (global $schemas i32 (i32.const {schemas}))
  (global $schemas_length i32 (i32.const {schemas_length}))
  (global $remote i32 (i32.const {remote}))
  (global $remote_length i32 (i32.const {remote_length}))
  (global $extra i32 (i32.const {extra}))
  (global $extra_length i32 (i32.const {extra_length}))
  (global $bytes i32 (i32.const {bytes}))
  (global $bytes_length i32 (i32.const {bytes_length}))
  (global $price i32 (i32.const {price}))
  (global $price_length i32 (i32.const {price_length}))
  (global $balance i32 (i32.const {balance}))
  (global $balance_length i32 (i32.const {balance_length}))
  (global $mime i32 (i32.const {mime}))
  (global $mime_length i32 (i32.const {mime_length}))
  (global $url i32 (i32.const {url}))
  (global $url_length i32 (i32.const {url_length}))
  (global $bad i32 (i32.const {bad}))
  (global $bad_length i32 (i32.const {bad_length}))
  (global $unknown i32 (i32.const {unknown}))
  (global $unknown_length i32 (i32.const {unknown_length}))
  (global $revision i32 (i32.const {revision}))
  (global $revision_length i32 (i32.const {revision_length}))
  (global $config i32 (i32.const {config}))
  (global $config_length i32 (i32.const {config_length}))
  (global $failure_code i32 (i32.const {failure}))
  (global $failure_code_length i32 (i32.const {failure_length}))
"#,
        result = RESULT,
        scratch = SCRATCH,
        artifact = ARTIFACT,
        descriptor = descriptor.pointer,
        descriptor_length = descriptor.length,
        schemas = schemas.pointer,
        schemas_length = schemas.length,
        remote = remote.pointer,
        remote_length = remote.length,
        extra = extra.pointer,
        extra_length = extra.length,
        bytes = bytes.pointer,
        bytes_length = bytes.length,
        price = price.pointer,
        price_length = price.length,
        balance = balance.pointer,
        balance_length = balance.length,
        mime = mime.pointer,
        mime_length = mime.length,
        url = url.pointer,
        url_length = url.length,
        bad = bad.pointer,
        bad_length = bad.length,
        unknown = unknown.pointer,
        unknown_length = unknown.length,
        revision = revision.pointer,
        revision_length = revision.length,
        config = config.pointer,
        config_length = config.length,
        failure = failure.pointer,
        failure_length = failure.length,
    );
    let functions = format!(
        r#"{globals}  (func $fail (param $code_pointer i32) (param $code_length i32) (result i32)
    (i32.store8 (global.get $result) (i32.const 1))
    (i32.store offset=4 (global.get $result) (local.get $code_pointer))
    (i32.store offset=8 (global.get $result) (local.get $code_length))
    (i32.store8 offset=12 (global.get $result) (i32.const 0))
    (global.get $result))
  (func (export "openflow:plugin/guest-lifecycle@1.1.0#activate") (result i32)
    (i32.store8 (global.get $result) (i32.const 0))
    (global.get $result))
  (func (export "openflow:plugin/guest-lifecycle@1.1.0#deactivate"))
  (func (export "openflow:plugin/guest-lifecycle@1.1.0#on-host-event") (param i32 i32 i32 i32 i32 i32 i64) (result i32)
    (i32.store8 (global.get $result) (i32.const 0))
    (global.get $result))
  (func (export "openflow:plugin/guest-media-provider@1.1.0#bind")
    (param i32 i32 i32 i32) (result i32)
{bind_prefix}{catalog})
  (func (export "openflow:plugin/guest-media-provider@1.1.0#generate")
    (param i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32) (result i32)
{generate_body})
  (func (export "openflow:plugin/guest-media-provider@1.1.0#resume")
    (param i32 i32 i32 i32 i32) (result i32)
{waiting}{resume_body}{completed})
  (func (export "openflow:plugin/guest-media-provider@1.1.0#cancel")
    (param i32 i32 i32 i32 i32) (result i32)
    (i32.store8 (global.get $result) (i32.const 0))
    (i32.store8 offset=4 (global.get $result) (i32.const 0))
    (global.get $result))
  (func (export "openflow:plugin/guest-media-provider@1.1.0#price")
    (param i32 i32 i32 i32 i32 i32 i32 i32) (result i32)
    (i32.store8 (global.get $result) (i32.const 0))
    (i32.store8 offset=4 (global.get $result) (i32.const 1))
    (i32.store offset=8 (global.get $result) (global.get $price))
    (i32.store offset=12 (global.get $result) (global.get $price_length))
    (global.get $result))
  (func (export "openflow:plugin/guest-media-provider@1.1.0#balance") (result i32)
    (i32.store8 (global.get $result) (i32.const 0))
    (i32.store8 offset=4 (global.get $result) (i32.const 1))
    (i32.store offset=8 (global.get $result) (global.get $balance))
    (i32.store offset=12 (global.get $result) (global.get $balance_length))
    (global.get $result))
"#,
        catalog = MEDIA_V1_1_CATALOG_BIND,
        waiting = MEDIA_V1_1_WAITING_RESUME,
        completed = MEDIA_V1_1_COMPLETED_RESUME,
    );
    format!(
        "(module\n{MEDIA_V1_1_IMPORTS}  (memory (export \"memory\") {pages})\n  (global $heap (mut i32) (i32.const {heap}))\n{REALLOC}{data}{functions})\n"
    )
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
