# Openflow Plugin SDK

`openflow-plugin-sdk` is the Rust SDK for Openflow `interactive-plugin` packages targeting WIT 1.4.0 or 1.5.0. The crate root generates the component bindings from `crates/plugins/wit/v1_4/plugin.wit` and exposes the `Plugin` trait with a default for every guest export. The `v1_5` module generates the 1.5.0 bindings from `crates/plugins/wit/v1_5/plugin.wit` and exposes the same layout for 1.5.0 plugins. A plugin implements the functions it uses and invokes the export macro once; it does not depend on `wit-bindgen` or copy the WIT contract.

## Minimal plugin

`Cargo.toml`:

```toml
[package]
name = "my-plugin"
version = "0.1.0"
edition = "2024"
publish = false

[lib]
crate-type = ["cdylib"]

[dependencies]
openflow-plugin-sdk = { path = "../Openflow-app/crates/plugin-sdk" }
```

`plugin.toml`:

```toml
schema_version = 1
id = "example.my-plugin"
name = "My Plugin"
version = "0.1.0"
world = "interactive-plugin"
wit_version = "1.4.0"

[permissions]

[contributions]
```

`src/lib.rs`:

```rust
use openflow_plugin_sdk::{Plugin, export_plugin};

struct MyPlugin;

impl Plugin for MyPlugin {}

export_plugin!(MyPlugin);
```

The empty implementation succeeds for `activate` and `on_host_event`, does nothing for `deactivate`, returns an empty section list for `prompt_sections`, and returns `Continue` for `before_turn` and `after_assistant`. `render_settings`, `on_settings_event`, `invoke_node_action`, `invoke_tool`, and `run_command` return `Failure` with code `plugins.capability_unavailable`.

## WIT 1.5.0 plugins

Plugins targeting `wit_version = "1.5.0"` use the `v1_5` module:

```rust
use openflow_plugin_sdk::v1_5::{Plugin, export_plugin};

struct MyPlugin;

impl Plugin for MyPlugin {}

export_plugin!(MyPlugin);
```

`v1_5::Plugin` keeps the 1.4 defaults and adds `prompt_layout`, `before_model_request`, `stream_gate`, `after_tool_result`, `render_assistant_surface`, and `on_assistant_surface_event`. The empty implementation returns an empty `PromptLayoutResult` from `prompt_layout`, an empty `RequestExtension` from `before_model_request`, `StreamDecision::Allow` from `stream_gate`, `ToolResultDecision::Keep` from `after_tool_result`, and `CommandResult::None` from `run_command`. `render_assistant_surface` and `on_assistant_surface_event` return `plugins.capability_unavailable`. Types are re-exported from `v1_5`, and `v1_5::host` re-exports `core`, `node`, `http`, `kv`, `assistant`, `model`, `asset`, and `workspace`.

## Depending on the SDK

A sibling checkout of the Openflow repository at `../Openflow-app` uses a path dependency, as the `Openflow-plugin` repository does:

```toml
[dependencies]
openflow-plugin-sdk = { path = "../Openflow-app/crates/plugin-sdk" }
```

A standalone plugin repository can use a git dependency pinned to an exact revision of `https://github.com/ZhiliangLiu/Openflow-app`:

```toml
[dependencies]
openflow-plugin-sdk = { git = "https://github.com/ZhiliangLiu/Openflow-app", rev = "46a5f5f4c3ba36d98fb341478b7170f8d4447b8e" }
```

## API surface

- `Plugin` has one associated function per guest export: `activate`, `deactivate`, `on_host_event`, `render_settings`, `on_settings_event`, `invoke_node_action`, `prompt_sections`, `before_turn`, `after_assistant`, `invoke_tool`, and `run_command`.
- `host::core`, `host::node`, `host::kv`, `host::http`, and `host::assistant` re-export the corresponding WIT interface functions and their argument types.
- WIT records, variants, and enums are re-exported from the crate root, including `Failure`, `HostEvent`, `ActionInput`, `PromptRequest`, `PromptSection`, `TurnDecision`, `ReplyDecision`, `ToolOutput`, and `CommandResult`.
- `failure(code)` builds a `Failure` with the given stable code and no detail key.
