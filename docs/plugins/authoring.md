# Plugin Authoring Guide

An Openflow plugin is a locally installed `.ofplugin` package: a ZIP archive with a TOML manifest, one WebAssembly Component that implements a single WIT world, and localization files. Openflow verifies the package and its ABI, shows the requested permissions for approval, and runs the component in a Wasmtime sandbox where every host call is limited by the manifest declaration, the approved grants, and the purpose of the current call.

This guide is self-contained. It defines the package format, every manifest field, the complete WIT contract, the declarative UI format, the localization format, the stable error codes, and the exact build, validation, packaging, install, and upgrade steps. It ends with three complete example plugins whose files can be copied into an empty directory and built without the Openflow repository.

## Plugin Worlds

A package declares exactly one world. The world fixes the host interfaces the component may import and the interfaces the component must export. All exports listed for a world are mandatory, whether or not the manifest contributes that capability. The manifest controls visibility and grants only.

| World | State in this release | Allowed imports | Mandatory exports | Allowed contributions |
| --- | --- | --- | --- | --- |
| `interactive-plugin` | Activatable | `host-core`, `host-node`, `host-http` in 1.0.0; add `host-kv` in 1.3.0; add `host-assistant` in 1.4.0 | `guest-lifecycle`, `guest-ui`, `guest-node-actions`; add `guest-assistant` in 1.4.0 | `settings_page`, `node_actions`; add `assistant` in 1.4.0 |
| `media-provider-plugin` | Activatable | `host-core`, `host-http` in 1.0.0; `host-core`, `host-http`, `host-media` in 1.1.0 and 1.2.0 | `guest-lifecycle`, `guest-media-provider` | `media_providers` (at least one) |
| `browser-plugin` | Inspect-only | All `interactive-plugin` 1.0.0 allowed imports plus `host-browser` | `guest-lifecycle`, `guest-ui`, `guest-node-actions` | `settings_page`, `node_actions` |

Interactive packages may target `openflow:plugin@1.0.0` with the contract printed above, the additive `openflow:plugin@1.3.0` contract in [WIT 1.3.0 interactive packages](#wit-130-interactive-packages), or the additive `openflow:plugin@1.4.0` contract in [WIT 1.4.0 interactive packages](#wit-140-interactive-packages) and [Assistant Extensions (WIT 1.4.0)](#assistant-extensions-wit-140). Media provider packages may target `openflow:plugin@1.0.0` with the contract printed above, the additive `openflow:plugin@1.1.0` media-only contract in [WIT 1.1.0 media packages](#wit-110-media-packages), or the `openflow:plugin@1.2.0` contract in [WIT 1.2.0 media packages](#wit-120-media-packages). `browser-plugin` accepts `1.0.0` only. A package whose `wit_version` does not match the world is rejected with `plugins.incompatible_version`.

`browser-plugin` packages pass package and manifest validation, but Openflow does not load them in this release: loading returns `plugins.capability_unavailable`. Do not target that world.

The `Allowed imports` column lists the interfaces a world allows, not a required import set. A component imports only the interfaces it calls: an `interactive-plugin` that never sends HTTP contains no `host-http` import and still passes ABI validation. The host requires every export, accepts any subset of the allowed imports, and rejects an import outside the allowed set, including WASI, with `plugins.incompatible_version`.

Every world also imports the type-only `types` interface, which declares the shared records and has no functions. It does not appear in the table because authors never call it directly.

Inside the sandbox a plugin has no filesystem, no clock, no threads, no randomness, and no network access other than the `host-http` import. All external data comes through WIT host calls. A component that imports WASI or any other interface fails ABI validation. A panic or trap destroys the running store; repeated faults eventually fault the plugin generation.

## Toolchain

| Tool | Requirement |
| --- | --- |
| Rust | 1.85 or newer, edition 2024 |
| Rust target | `wasm32-unknown-unknown` |
| `wit-bindgen` | `=0.60.0` |
| `wasm-tools` | A release from the 1.254 line for 1.0.0 packages, or the 1.264 line for 1.1.0 through 1.4.0 packages |
| `zip` or Python | Info-ZIP `zip` 3.0 or a compatible implementation with `-X`, `-D`, `-9`, and `-r`, or Python 3 with the standard `zipfile` module |

The host compiles components with Wasmtime 51.0.1 and parses WIT with `wit-component` and `wit-parser` pinned to `=0.264.0` in the workspace `Cargo.toml`. Guest bindings from `wit-bindgen` 0.60.0 are built on the `wit-*` 0.254 line; the component binary format is versioned and validated by the host, so the 1.0.0 examples built with that line keep loading. For 1.1.0 and 1.2.0 media packages and 1.3.0 and 1.4.0 interactive packages use a `wasm-tools` release from the 1.264 line, whose component encoding matches the host's 0.264 WIT line. `wit-bindgen` 0.57.1 is built on 0.247 and 0.61 on 0.258; those are different lines and are not the tested pairing. Confirm the resolved line with:

```sh
cargo tree -p example-settings-page -i wit-parser
```

The host rejects a component whose binary encoding version is not 13. `wasm-tools` releases that emit encoding version 13 produce valid input; the package validator checks the first eight bytes of `plugin.wasm` (`\0asm` followed by `0d 00 01 00`).

## Plugin SDK

The repository provides `openflow-plugin-sdk` in `crates/plugin-sdk` for `interactive-plugin` packages targeting WIT 1.4.0. It generates the bindings from the host's WIT 1.4.0 contract, provides defaults for every `Plugin` trait method, and re-exports the host interfaces as `host::core`, `host::node`, `host::kv`, `host::http`, and `host::assistant`. A plugin built with the SDK does not copy the WIT contract or depend on `wit-bindgen` itself.

A minimal plugin has a `Cargo.toml` dependency and a `src/lib.rs` that implements `Plugin` and invokes `export_plugin!`:

```toml
[dependencies]
openflow-plugin-sdk = { path = "../Openflow-app/crates/plugin-sdk" }
```

```rust
use openflow_plugin_sdk::{Plugin, export_plugin};

struct MyPlugin;

impl Plugin for MyPlugin {}

export_plugin!(MyPlugin);
```

The empty implementation succeeds for `activate` and `on_host_event`, does nothing for `deactivate`, returns no sections from `prompt_sections`, returns `Continue` from `before_turn` and `after_assistant`, and returns `plugins.capability_unavailable` from `render_settings`, `on_settings_event`, `invoke_node_action`, `invoke_tool`, and `run_command`. A standalone repository can instead pin the SDK to a revision of `https://github.com/ZhiliangLiu/Openflow-app` in its dependency table.

## Project Layout

```text
my-plugin/
├── Cargo.toml
├── plugin.toml
├── src/lib.rs
├── wit/plugin.wit
├── i18n/
│   ├── en.json
│   └── zh-CN.json
├── skills/                (optional, 1.4.0)
│   └── review/SKILL.md
├── teams/                 (optional, 1.4.0)
│   └── writing-team/team.json
└── tools/                 (optional, 1.4.0)
    └── lookup.schema.json
```

`wit/plugin.wit` is a copy of the host contract for the package's `wit_version`: the 1.0.0 contract printed in [The WIT Contract](#the-wit-contract), `crates/plugins/wit/v1_3/plugin.wit`, or `crates/plugins/wit/v1_4/plugin.wit`. Copy it verbatim; the 1.0.0 file includes all three worlds even when the package targets only one of them. A plugin built with `openflow-plugin-sdk` does not carry `wit/plugin.wit`; the SDK generates the bindings from the host crate. `i18n/en.json` is mandatory. `i18n/<locale>.json` files for other locales are optional. Cargo build output, `src/`, `Cargo.toml`, and the WIT file are build inputs and must never appear inside the `.ofplugin` archive. The optional `skills/`, `teams/`, and `tools/` directories are 1.4.0 assistant package resources described in [Assistant Package Layout and Limits](#assistant-package-layout-and-limits).

## The WIT Contract

`wit/plugin.wit` is the complete 1.0.0 contract. It is identical for every 1.0.0 package and must not be edited. The host selects the world named in `plugin.toml`. The file's SHA-256 is `f98f4ac7adf01dd73dda8e0acc67aafe790c91a0e3390d3d100ac3210212284e`; the three 1.0.0 examples at the end of this guide ship exactly these bytes.

```wit
package openflow:plugin@1.0.0;

interface types {
  record failure {
    code: string,
    detail-key: option<string>,
  }

  record config {
    revision: string,
    json: string,
  }

  record node-lease {
    token: string,
  }

  record media-handle {
    token: string,
  }

  record tab-lease {
    token: string,
  }

  record capture-lease {
    token: string,
  }

  record download-handle {
    token: string,
  }

  enum media-type {
    image,
    video,
    audio,
  }

  record reference {
    role: string,
    media: media-handle,
    media-type: media-type,
  }

  record action-input {
    node: node-lease,
    media-type: media-type,
  }

  record node-input {
    prompt: string,
    references: list<reference>,
  }

  record download-ready {
    capture: capture-lease,
    download: download-handle,
    media-type: media-type,
    size-bytes: u64,
  }

  variant host-event {
    node-cancelled(node-lease),
    download-completed(download-ready),
    browser-closed,
  }
}

interface host-core {
  use types.{config, failure};
  get-config: func() -> result<config, failure>;
  set-config: func(expected-revision: string, json: string) -> result<config, failure>;
}

interface host-node {
  use types.{failure, node-input, node-lease};
  read-input: func(node: node-lease) -> result<node-input, failure>;
  set-status: func(node: node-lease, label-key: string, cancellable: bool) -> result<_, failure>;
  clear-status: func(node: node-lease) -> result<_, failure>;
}

interface host-http {
  use types.{failure, media-handle};

  enum method {
    get,
    post,
    put,
    patch,
    delete,
  }

  record header {
    name: string,
    value: string,
  }

  variant part-data {
    text(string),
    media(media-handle),
  }

  record part {
    name: string,
    data: part-data,
  }

  variant body {
    empty,
    bytes(list<u8>),
    multipart(list<part>),
  }

  record request {
    method: method,
    url: string,
    headers: list<header>,
    body: body,
    use-bound-auth: bool,
  }

  record response {
    status: u16,
    headers: list<header>,
    body: list<u8>,
  }

  send: func(value: request) -> result<response, failure>;
}

interface host-browser {
  use types.{capture-lease, download-handle, failure, media-handle, node-lease, tab-lease};

  enum page-state {
    ready,
    sign-in,
    unavailable,
  }

  open-tab: func(url: string) -> result<tab-lease, failure>;
  close-tab: func(tab: tab-lease) -> result<_, failure>;
  query-state: func(tab: tab-lease) -> result<page-state, failure>;
  element-present: func(tab: tab-lease, selector: string) -> result<bool, failure>;
  fill-text: func(tab: tab-lease, selector: string, value: string) -> result<_, failure>;
  attach-files: func(tab: tab-lease, selector: string, files: list<media-handle>) -> result<_, failure>;
  arm-capture: func(tab: tab-lease, node: node-lease) -> result<capture-lease, failure>;
  disarm-capture: func(capture: capture-lease) -> result<_, failure>;
  adopt-download: func(capture: capture-lease, download: download-handle) -> result<_, failure>;
}

interface guest-lifecycle {
  use types.{failure, host-event};
  activate: func() -> result<_, failure>;
  deactivate: func();
  on-host-event: func(event: host-event) -> result<_, failure>;
}

interface guest-ui {
  use types.{failure};
  render-settings: func() -> result<string, failure>;
  on-settings-event: func(event-json: string) -> result<string, failure>;
}

interface guest-node-actions {
  use types.{action-input, failure};
  invoke: func(action-id: string, input: action-input) -> result<_, failure>;
}

interface guest-media-provider {
  use types.{failure, media-type, reference};

  record binding {
    provider-id: string,
    settings-json: string,
  }

  record legacy-mapping {
    format-id: string,
    remote-id-key: option<string>,
    model-key: option<string>,
    media-type-key: string,
  }

  record catalog {
    descriptor-json: string,
    model-schemas-json: string,
    legacy-mappings: list<legacy-mapping>,
  }

  record generate-request {
    model-id: string,
    media-type: media-type,
    prompt: string,
    negative-prompt: option<string>,
    mode: string,
    parameters-json: string,
    references: list<reference>,
    reference-order: list<u32>,
  }

  record task-data {
    remote-id: option<string>,
    extra-json: string,
  }

  record remote-artifact {
    url: string,
    expires-at-unix-ms: option<u64>,
  }

  record inline-artifact {
    media-type: media-type,
    bytes: list<u8>,
  }

  variant artifact {
    remote(remote-artifact),
    inline(inline-artifact),
  }

  variant submission {
    pending(task-data),
    completed(list<artifact>),
  }

  variant poll {
    waiting(option<f32>),
    completed(list<artifact>),
    failed,
    cancelled,
  }

  enum cancel-outcome {
    cancelled,
    already-finished,
    unsupported,
    unconfirmed,
  }

  record price-request {
    model-id: string,
    media-type: option<media-type>,
    parameters-json: string,
    reference-metadata-json: string,
  }

  bind: func(value: binding) -> result<catalog, failure>;
  generate: func(request: generate-request) -> result<submission, failure>;
  resume: func(task: task-data) -> result<poll, failure>;
  cancel: func(task: task-data) -> result<cancel-outcome, failure>;
  price: func(request: price-request) -> result<option<string>, failure>;
  balance: func() -> result<option<string>, failure>;
}

world interactive-plugin {
  import host-core;
  import host-node;
  import host-http;
  export guest-lifecycle;
  export guest-ui;
  export guest-node-actions;
}

world media-provider-plugin {
  import host-core;
  import host-http;
  export guest-lifecycle;
  export guest-media-provider;
}

world browser-plugin {
  include interactive-plugin;
  import host-browser;
}
```

### Worlds and Interfaces

`interactive-plugin` must export every function in `guest-lifecycle`, `guest-ui`, and `guest-node-actions`. It may import any subset of `host-core`, `host-node`, and `host-http`.

`media-provider-plugin` must export every function in `guest-lifecycle` and `guest-media-provider`. It may import any subset of `host-core` and `host-http`, plus `host-media` in the 1.1.0 package.

`browser-plugin` includes `interactive-plugin` and additionally allows `host-browser`. It has the same mandatory exports as `interactive-plugin`. `wit_bindgen::generate!` emits an import only for an interface the guest actually calls, so the built component normally contains fewer imports than the world allows.

The world passed to `wit_bindgen::generate!` must equal the `world` value in `plugin.toml`. The host type-checks the resulting component against the declared world, and a mismatch fails with `plugins.incompatible_version`.

### WIT 1.1.0 media packages

`openflow:plugin@1.1.0` is an additive, media-only package. Copy `crates/plugins/wit/v1_1/plugin.wit` verbatim, set `wit_version = "1.1.0"`, use `world = "media-provider-plugin"`, and keep the 1.0.0 contract above available for packages that stay on 1.0.0. The 1.1.0 package changes the shared interface identity, so a component built for 1.1.0 does not load under a 1.0.0 manifest, and the reverse is also rejected with `plugins.incompatible_version`. The browser world exists only in 1.0.0; the interactive world adds 1.3.0 below.

The 1.1.0 world is:

```wit
world media-provider-plugin {
  import host-core;
  import host-http;
  import host-media;
  export guest-lifecycle;
  export guest-media-provider;
}
```

`types` adds `staging-handle { token: string }` and `media-info { media-type: media-type, mime-type: string, size-bytes: u64 }`. The `guest-lifecycle`, `binding`, `catalog`, `generate-request`, `task-data`, `price-request` and `cancel-outcome` declarations are unchanged from 1.0.0. `artifact` gains a third case:

```wit
record staged-artifact {
  staging: staging-handle,
}

variant artifact {
  remote(remote-artifact),
  inline(inline-artifact),
  staged(staged-artifact),
}
```

`host-http` keeps `send` and adds:

```wit
variant body {
  empty,
  bytes(list<u8>),
  multipart(list<part>),
  media(media-handle),
}

record staged-response {
  status: u16,
  headers: list<header>,
  staging: staging-handle,
  size-bytes: u64,
}

send-staged: func(value: request) -> result<staged-response, failure>;
```

`host-media` is new:

```wit
interface host-media {
  use types.{failure, media-handle, media-info, media-type, staging-handle};

  info: func(media: media-handle) -> result<media-info, failure>;
  read: func(media: media-handle, offset: u64, length: u32) -> result<list<u8>, failure>;
  stage: func(media-type: media-type, mime-type: string, bytes: list<u8>)
    -> result<staging-handle, failure>;
}
```

#### Reference bytes

The host leases reference files to the guest for one provider call and hands them out as `generate-request.references[].media` handles. `info` returns the media type, MIME type and exact size. `read(handle, offset, length)` returns at most 4 MiB per call and rejects `offset + length` past `size-bytes` with `plugins.permission_denied`; read large references in 1 MiB or 4 MiB chunks and never request beyond the reported size.

`body::media(handle)` on a `host-http` request uploads the same leased bytes with the lease's MIME type and without base64 or a guest-side copy. It fails with `plugins.permission_denied` when the handle was not leased for the current plugin generation. Multipart bodies remain unavailable in this release and return `plugins.capability_unavailable`.

#### Staging

Large results never travel inline. `host-media.stage(media-type, mime-type, bytes)` writes the bytes under the project workspace and returns an opaque `staging-handle`; `host-http.send-staged(request)` performs a normal request and writes its response body to the same staging store. Return the handle as `artifact::staged(staged-artifact)` from `generate` or `resume`. A staged artifact must carry a handle created during the same guest call; an unknown token fails the call with `plugins.stale_handle`. The host caps one staged file at 100 MiB and accepts at most eight staged files and 256 MiB per call. Inline artifacts remain limited to 2 MiB per item and in total; a larger inline result is rejected.

In a 1.2.0 package a `resume` call that performs a `send-staged` download may run up to the catalog `downloadMs` (at most 5 minutes) instead of the 60-second resume cap, so a large result on a slow link can finish in one poll. The transfer is bounded by that same call deadline, and a `resume` call that does no staged download keeps the cap.

Staging handles are opaque. Never persist or compare them. The host records the staging file in the task checkpoint before delivering it, so recovery re-delivers the recorded file without calling `generate` or `resume` and without downloading again.

#### Bound auth

The provider catalog declares `auth { header, origin or originFromSetting, pathPrefixes }` and an optional `scheme`; the secret lives only in the host keyring. A guest never receives it. Set `use-bound-auth = true` on `host-http` requests that target that exact origin and a declared path prefix; the host injects the header. The request is rejected with `plugins.permission_denied` when the URL is not an approved https origin, the origin differs, the path does not start with a declared prefix, or the auth origin is not in the approved grants. A request with `use-bound-auth = true` outside a media provider call fails with `plugins.capability_unavailable`. The host removes guest-supplied `authorization`, `cookie`, `proxy-*`, hop-by-hop and configured auth headers before sending, filters response headers, and redacts the secret from response bodies up to 1 MiB.

`authorization` is a valid configured auth header; guest-supplied `Authorization` is always removed before the host injects the configured value. When `scheme` is declared, the injected value is `"<scheme> <secret>"`, for example `Bearer sk-...`; without a scheme the raw secret is sent. Stored keys may include a leading `Bearer ` even when the catalog declares the scheme; the host strips one such prefix before the key is used or hashed.

A 1.2.0 package may use `originFromSetting` instead of a static `origin`. It must name the `baseUrl` catalog rule field, and the host reads the saved value when the provider registers. The value must be `http://127.0.0.1:<port>` with an explicit non-zero port, no user name, password, query, fragment, or path; a `localhost` host is normalized to `127.0.0.1`. The package must declare `loopback = true`, and the user must confirm that exact origin for this provider in its settings; the host stores the confirmation as `loopbackOrigin` next to `baseUrl` and re-confirms whenever `baseUrl` changes. The host rejects the provider with `providers.invalid_config` when the setting is not a canonical loopback origin, the permission was not approved, or the confirmed origin differs. Registration stays `Pending` while the setting is absent. At egress, loopback is allowed only for the exact origin and port, only with `use-bound-auth = true`, and only under a declared path prefix. The host never follows redirects and never sends credentials cross-origin. Plaintext HTTP to `127.0.0.1` cannot authenticate the peer: any local process that binds the granted port can receive the key, so keep the grant to the exact port the user started.

#### Failure codes and timeouts

For a 1.1.0 media call the host preserves the following guest `failure.code` values in the provider error instead of folding them into `plugins.trap`:

| Domain code | Meaning |
| --- | --- |
| `providers.unauthorized` | Missing, expired or rejected credential |
| `providers.rate_limited` | Remote rate limit; the host may retry |
| `providers.server_error` | Remote server failure; the host may retry |
| `providers.network` | Connection, DNS or TLS failure |
| `providers.bad_response` | Malformed or unexpected remote response |
| `providers.task_failed` | The remote task ended in a terminal failure |
| `providers.result_unknown` | The remote task state cannot be determined |
| `providers.unsupported` | The provider cannot perform the request |
| `providers.invalid_config` | The provider configuration or model request is invalid |
| `providers.request_too_large` | The request exceeds a provider or host limit |
| `providers.cancelled` | The remote task was cancelled |
| `providers.audio_conversion_unavailable` | MP3 output needs an FFmpeg build with the `libmp3lame` encoder |

Return these as `failure { code: "providers.rate_limited", detail-key: none }`; the full `providers.` prefix is required. Any other code keeps the 1.0.0 behavior, including the existing `plugins.*` codes. Plugin, configuration, lease and UI failures keep their `plugins.*` meaning.

The host owns the call deadlines; a guest cannot extend them. Provider calls use these host caps, and the catalog `timeouts` may only lower them, except that a 1.2.0 catalog may raise the generate and task budgets within their caps, and the host raises one `resume` call that performs a `host-http.send-staged` download to the catalog `downloadMs` (at most 5 minutes) when that is later than the resume deadline. A 1.1.0 package keeps the 60-second resume cap and its catalog `downloadMs` still bounds only host-side downloads of remote artifacts:

| Call | Host deadline |
| --- | --- |
| `bind` | 15 s |
| `generate` | 60 s; `generateMs` sets the call budget from 1 ms to 20 minutes |
| readiness retries | No call of their own; `readinessMs` (default 0) caps the repeated `generate` attempts up to 60 minutes |
| `resume` | 60 s; a 1.2.0 catalog may raise a resume that performs a `send-staged` download to `downloadMs`, at most 5 minutes |
| `cancel` | 30 s |
| `price` | 8 s |
| `balance` | 20 s |
| task | 30 minutes; `taskMs` may raise it to 2 hours in a 1.2.0 catalog |

Media stores receive 1,000,000,000 fuel units and up to 512 MiB of linear memory per call. A submit that needs longer than the generate budget must use background work and return `submission::pending`; `resume` performs one status request per call and the host owns the poll backoff.

### WIT 1.2.0 media packages

`openflow:plugin@1.2.0` is a media-only package. Copy `crates/plugins/wit/v1_2/plugin.wit` verbatim, set `wit_version = "1.2.0"`, use `world = "media-provider-plugin"`, and declare `loopback = true` when the provider connects to a local service. Everything in the 1.1.0 contract stays available. The 1.2.0 world is:

```wit
world media-provider-plugin {
  import host-core;
  import host-http;
  import host-media;
  export guest-lifecycle;
  export guest-media-provider;
}
```

`guest-media-provider` adds a `deferred` case to `submission`:

```wit
variant submission {
  pending(task-data),
  deferred(option<f32>),
  completed(list<artifact>),
}
```

`deferred(seconds)` promises that the request was not submitted and that calling `generate` again with the same request is safe. The optional value suggests a wait in seconds; the host clamps it to 1 through 30 and defaults to 5. While a catalog declares a non-zero `readinessMs`, the host keeps retrying `generate` until the readiness budget expires. When the budget expires without a submission, the task ends as not submitted and can be started again; nothing was charged. A restart during that wait ends the task as result unknown, because the host cannot tell whether the last `generate` call had already sent the request; the request and its reference bytes live only in host memory and are never replayed. Once `generate` returns `pending`, the host checkpoints the remote id and never calls `generate` again for that task, so a later timeout or cancel keeps the remote id and resumes from it.

`host-media` adds:

```wit
enum audio-format {
  mp3,
}

record audio-conversion {
  format: audio-format,
  sample-rate: option<u32>,
  bitrate-kbps: option<u16>,
}

convert-audio: func(bytes: list<u8>, options: audio-conversion) -> result<list<u8>, failure>;
```

`convert-audio` is available only during `generate` and `resume`. The input must be 1 byte to 32 MiB of RIFF/WAVE audio, `sample-rate` must be 8,000 through 48,000 when present, and `bitrate-kbps` must be 64, 96, 128, or 192 when present. The host runs the user's configured FFmpeg with the `libmp3lame` encoder. A missing FFmpeg or encoder returns `plugins.capability_unavailable`, which a provider maps to `providers.audio_conversion_unavailable`; a guest never receives WAV bytes labelled as MP3.

The catalog may add these fields in 1.2.0. A 1.1.0 or 1.0.0 catalog that contains any of them is rejected with `providers.invalid_config`.

| Field | Where | Meaning |
| --- | --- | --- |
| `scheme` | `auth` | Auth scheme prefixed to the injected secret, such as `Bearer` |
| `originFromSetting` | `auth` | Must name `baseUrl`; the saved value supplies the auth origin and replaces `origin` |
| `generateMs` | `timeouts` | Generate call budget, default 60 s, capped at 20 minutes |
| `readinessMs` | `timeouts` | Total readiness retry budget, default 0, capped at 60 minutes |

The 1.2.0 media contract is additive. A component built for 1.2.0 loads only under a 1.2.0 manifest, and 1.0.0 and 1.1.0 packages keep their existing behavior.

### WIT 1.3.0 interactive packages

`openflow:plugin@1.3.0` is an additive, interactive-only package. Copy `crates/plugins/wit/v1_3/plugin.wit` verbatim, set `wit_version = "1.3.0"`, and use `world = "interactive-plugin"`. The world is:

```wit
world interactive-plugin {
  import host-core;
  import host-node;
  import host-http;
  import host-kv;
  export guest-lifecycle;
  export guest-ui;
  export guest-node-actions;
}
```

The exports and `host-core` and `host-http` stay unchanged. `types` adds `prompt-source { text: string, revision: string }`. `host-node` adds:

```wit
read-prompt-source: func(node: node-lease) -> result<prompt-source, failure>;
write-prompt: func(node: node-lease, expected-revision: string, prompt: string)
  -> result<string, failure>;
```

`host-kv` is new:

```wit
interface host-kv {
  use types.{failure};
  get: func(key: string) -> result<option<string>, failure>;
  set: func(key: string, value: string) -> result<_, failure>;
  delete: func(key: string) -> result<_, failure>;
  %list: func(prefix: string) -> result<list<string>, failure>;
}
```

A component built for 1.3.0 loads only under a 1.3.0 manifest; 1.0.0, 1.1.0 and 1.2.0 packages keep their existing behavior. The `node_write` and `storage` permissions are accepted on `interactive-plugin` 1.3.0 and 1.4.0 manifests; declaring either on another world or version is rejected with `plugins.incompatible_version`.

#### Source prompts and write-back

| Host call | Permission | Contract |
| --- | --- | --- |
| `read-input(node)` | `node_read` and `allows-node-read(media-type)` | Returns the compiled prompt and rendered references. It is a read-only view of what will be sent. If the node does not compile, the call fails; do not write this text back |
| `read-prompt-source(node)` | `node_read` and `allows-node-read(media-type)` | Returns the logical source prompt text (without XML escaping; `@{...}` reference syntax is kept verbatim) and the opaque source file `revision`. It works even when the node has compilation errors, as long as the recipe source and `<prompt>` element can be found |
| `write-prompt(node, expected-revision, prompt)` | `node_read` and `node_write` and `allows-node-write(media-type)` | Replaces only the `<prompt>` source text and returns the new source file revision. One successful write is one undoable project edit |

`write-prompt` writes the source prompt, not the compiled prompt. Preserve reference syntax in `prompt`; a prompt that breaks references or introduces any new compilation diagnostic after the host recompiles is rejected with `plugins.invalid_input` and the file is left unchanged. Prompts longer than 100,000 characters are also rejected with `plugins.invalid_input` and are never truncated. If `expected-revision` or the source slice no longer matches the file, the host returns `plugins.node_conflict` and keeps the user's edit. A node that is generating, or that already runs another plugin action, returns `plugins.node_busy`. A node action can run for up to 120 seconds; use `set-status` with `cancellable = true` while waiting on a model. After cancellation, expiry or revocation, 1.3.0 node calls return `plugins.lease_expired` (1.0.0 keeps `plugins.stale_handle`). A valid lease whose node was deleted, renamed, retyped, changed media type, or whose project epoch changed returns `plugins.stale_handle`.

`read-prompt-source` and `write-prompt` are valid only during a node action. `read-input` remains the compiled prompt for display and generation requests; `read-prompt-source` is the source text to edit.

#### Plugin storage (`host-kv`)

`host-kv` requires `permissions.storage = true`. Data is stored per plugin id in the Openflow data directory under `plugins/kv/<plugin-id>/`, not inside projects. Keys are 1 to 256 Unicode characters; each value is at most 256 KiB (262,144 UTF-8 bytes); and one plugin may store at most 16 MiB of values in total. A key or value over a limit, or an operation that would exceed the 16 MiB total, returns `plugins.kv_limit_exceeded`.

Each key is written atomically by replacing a temporary file, so a crash never leaves a half-written value; there are no multi-key transactions. Keys are encoded to safe filenames, so arbitrary key strings cannot escape the plugin directory. `delete` on a missing key succeeds. `list(prefix)` returns matching keys in lexicographic order and at most 1,000 keys.

Upgrading a plugin keeps its KV data. Uninstalling a plugin keeps its local data, including KV. The separate **Delete local data…** confirmation removes the package copy, configuration, credentials and plugin KV data; an uninstalled plugin cannot write KV data. The host exposes no UI to browse plugin KV data; users remove it only through that confirmation.

#### Node action concurrency and instance lifetime

A plugin runs at most one node action at a time, even on different nodes; a second action returns `plugins.plugin_busy`. A node accepts at most one plugin action at a time across all plugins; a second action on the same node returns `plugins.node_busy`, and a node that is currently generating returns `plugins.node_busy`. Node action admission, including the node and plugin checks and the running reservation, is atomic. Running an action on a node does not cancel an earlier action. The host greys out disabled node-action menu entries while a node is generating, the node has a running action, or the plugin already has a running action.

Cancelling or timing out a node action discards the plugin instance and clears its pending call queue; the next call instantiates a fresh store and runs `activate` again, so all in-memory state is lost. Store state that must survive between actions in `host-kv`, never in a `static` or instance memory. A timeout or guest fault counts toward the fault limit: three faults or timeouts within ten minutes disable the plugin; cancellation does not count as a fault. Long actions must bound their own work and set a cancellable status so the user can stop them.

While a plugin has a running node action, its settings page does not call `render-settings` or `on-settings-event`. Opening or refreshing settings shows the host's busy state instead, and the page reloads automatically when the action finishes; settings events sent while busy return `plugins.plugin_busy`.

### WIT 1.4.0 interactive packages

`openflow:plugin@1.4.0` is an additive, interactive-only package. Copy `crates/plugins/wit/v1_4/plugin.wit` verbatim, set `wit_version = "1.4.0"`, and use `world = "interactive-plugin"`. The world is:

```wit
world interactive-plugin {
  import host-core;
  import host-node;
  import host-http;
  import host-kv;
  import host-assistant;
  export guest-lifecycle;
  export guest-ui;
  export guest-node-actions;
  export guest-assistant;
}
```

The package keeps every 1.3.0 interface and adds the `host-assistant` and `guest-assistant` interfaces, the six assistant permissions, and the `[contributions.assistant]` table. `types` adds:

```wit
enum run-scope { main, child, scheduled, prompt-help }
enum run-source { user, sub-agent, automation }
enum assistant-contribution {
  skills,
  teams,
  sections,
  replace-all,
  tools,
  commands,
  before-turn,
  after-assistant,
}
record contribution-state {
  kind: assistant-contribution,
  authorized: bool,
  enabled: bool,
}
```

`host-assistant` is new:

```wit
interface host-assistant {
  use types.{failure, assistant-contribution, contribution-state};

  sections-changed: func() -> result<_, failure>;
  contribution-states: func() -> result<list<contribution-state>, failure>;
  set-contributions: func(kinds: list<assistant-contribution>, enabled: bool)
    -> result<list<contribution-state>, failure>;
}
```

`guest-assistant` is new and mandatory:

```wit
interface guest-assistant {
  use types.{failure, run-scope, run-source};

  enum section-placement { prefix, suffix, replace-all }

  record prompt-section {
    name: string,
    placement: section-placement,
    order: s32,
    text: string,
    interpolate: bool,
    dynamic: bool,
  }

  record prompt-request {
    session-id: string,
    scope: run-scope,
    source: run-source,
    model-id: string,
    sections-revision: u64,
    locale: string,
    section-budget: u32,
    replace-budget: u32,
  }

  enum delivery-kind { immediate, steer, follow-up }

  record turn-input {
    session-id: string,
    scope: run-scope,
    source: run-source,
    delivery: delivery-kind,
    text: string,
    attachment-count: u32,
    locale: string,
  }

  variant turn-decision {
    continue,
    rewrite(string),
    reject(string),
  }

  enum reply-outcome { completed, failed }

  record assistant-reply {
    session-id: string,
    scope: run-scope,
    source: run-source,
    outcome: reply-outcome,
    text: string,
    tool-names: list<string>,
    locale: string,
  }

  variant reply-decision {
    continue,
    add-context(string),
  }

  record tool-output {
    text: string,
    is-error: bool,
  }

  variant command-result {
    none,
    insert-text(string),
    toast(string),
  }

  prompt-sections: func(request: prompt-request) -> result<list<prompt-section>, failure>;
  before-turn: func(input: turn-input) -> result<turn-decision, failure>;
  after-assistant: func(reply: assistant-reply) -> result<reply-decision, failure>;
  invoke-tool: func(name: string, arguments-json: string) -> result<tool-output, failure>;
  run-command: func(name: string, args: string, session-id: string) -> result<command-result, failure>;
}
```

A component built for 1.4.0 loads only under a 1.4.0 manifest. 1.0.0, 1.1.0, 1.2.0, and 1.3.0 packages keep their existing behavior, and a 1.3.0 package does not need to export `guest-assistant` or import `host-assistant`. Assistant permissions and `[contributions.assistant]` are accepted only on `interactive-plugin` 1.4.0; declaring them on any other world or version is rejected with `plugins.invalid_package`. See [Assistant Extensions (WIT 1.4.0)](#assistant-extensions-wit-140) for every assistant capability and host call.

### Lifecycle

| Export | Contract |
| --- | --- |
| `activate() -> result<_, failure>` | Called when the generation starts and every time a fault has destroyed the store and the next call recreates it, with a 5 second budget. It may read configuration but must not write configuration or send HTTP. A failure aborts activation; during a restart it counts as a fault and the call that triggered the restart fails. |
| `deactivate()` | Called when the plugin is disabled, uninstalled, or replaced by an upgrade, with a 500 millisecond budget. It takes no result. Keep it short and free of side effects. The host drops the store after the budget expires. |
| `on-host-event(event) -> result<_, failure>` | Receives `download-completed` and `browser-closed`. The host attempts to deliver `node-cancelled` after a node action is cancelled. When cancellation interrupts a running call, the generation is already faulted and its store is dropped, so the event does not run; treat it as best-effort and do not use it to observe cancellation. The call purpose is not a node action, so `read-input`, `set-status`, and `clear-status` are rejected inside it. A returned failure is logged and does not fault the generation. |

Exports of one plugin run one at a time on the same store. State kept in a `static` persists across calls until a fault drops the store; the next call runs `activate` again in a fresh store, so statics start from their initial values.

### Settings Page

| Export | Contract |
| --- | --- |
| `render-settings() -> result<string, failure>` | Returns a complete declarative UI tree as JSON. The host assigns revision 1 to the first accepted tree and increments the revision for every accepted response. |
| `on-settings-event(event-json) -> result<string, failure>` | Receives one host-validated event as JSON and returns a complete replacement tree. |

`render-settings` and `on-settings-event` are only called when `contributions.settings_page = true`. Calling them on a plugin without that contribution returns `plugins.capability_unavailable`. While the plugin is executing a node action, neither export is called; `render-settings` returns a host busy view, `on-settings-event` returns `plugins.plugin_busy`, and the settings page shows the busy copy until the plugin's activity ends.

The event JSON has the form `{"revision":1,"id":"settings.save","kind":"click","value":null}`. `kind` is `click` for buttons and `commit` for switches, text inputs and selects. `value` is `null` for a click, a boolean for a switch commit, a string of at most 4096 Unicode characters for a text input commit, and a selected option value for a select commit. Multiline text inputs commit on blur or Cmd/Ctrl+Enter, not on every keystroke. Events whose revision does not match the latest accepted tree, whose node does not accept that event kind, or whose value has the wrong type are rejected before the guest is called, with `plugins.stale_handle` or `plugins.invalid_ui`. If the guest returns an unchanged tree for a committed value, the host resets that control to the value in the returned tree.

### Node Actions

`invoke(action-id, input)` runs one declared node action. `input.node` is a lease for the selected node and `input.media-type` is its media type. The lease is only valid for this invocation. The host calls `invoke` only when the action id is declared in the manifest, the plugin has the approved `node_read` permission, and the action lists that node's media type; only a single selected node is supported. One plugin can run only one node action at a time and one node accepts only one plugin action at a time across plugins; a node that is generating rejects actions too.

| Host call | Requirement |
| --- | --- |
| `read-input(node)` | `permissions.node_read = true`; only during a node action |
| `read-prompt-source(node)` | `permissions.node_read = true`; only during a node action; 1.3.0 packages |
| `write-prompt(node, expected-revision, prompt)` | `permissions.node_read = true` and `permissions.node_write = true`; only during a node action; 1.3.0 packages |
| `set-status(node, label-key, cancellable)` | `permissions.node_status = true`; only during a node action; `label-key` must be an exact key in `i18n/en.json` |
| `clear-status(node)` | `permissions.node_status = true`; only during a node action |

`set-status` resolves `label-key` with an exact, case-sensitive lookup in `en.json`; it has no literal fallback. A value that is not a key in `en.json` returns `plugins.permission_denied` and no status is stored. Locale keys are limited to 128 Unicode characters, so a status key cannot exceed that; the runtime has no separate byte limit for this argument. The `label_key` field in `[[contributions.node_actions]]` is a different value and is limited to 1–128 ASCII bytes. Status text is localized at display time with the interface locale, then the base language, then `en`, so use fixed dictionary keys. A status label is always a fixed `i18n/en.json` key in this release; configuration values and other dynamic text can never appear in it.

A status with `cancellable = true` shows a cancel button on the node card. Cancelling revokes the host-side lease and interrupts the running call; the host then attempts to deliver `node-cancelled` for the same lease. Cancelling or timing out destroys the store, clears the pending call queue, and the action is not replayed, but the generation stays enabled: the next call creates a fresh store and runs `activate` again. Because the cancellation event arrives under a different call purpose, clear or change status only inside `invoke`, never inside `on-host-event`. Host calls attempted after cancellation return `plugins.cancelled` or, in 1.3.0 node calls, `plugins.lease_expired` (1.0.0 returns `plugins.cancelled` or `plugins.stale_handle`); treat these from `clear-status`, `read-input`, and `set-status` as a normal cancellation, return `Ok(())`, and do not issue another status call. A node action has a separate 120-second timeout; timeouts and traps count as faults, while cancellation does not.

### Media Provider

| Export | Contract |
| --- | --- |
| `bind(binding) -> result<catalog, failure>` | Called for one provider instance. `binding.provider-id` must equal the declared contribution id. `settings-json` is supplied by the host binding. Returns a descriptor, model schemas, and legacy mappings. |
| `generate(request) -> result<submission, failure>` | Starts one generation. Return `submission::pending(task-data)` with an optional `remote-id` and opaque `extra-json`, or `submission::completed(artifacts)` when the result is already available. |
| `resume(task) -> result<poll, failure>` | Polls one task. Return `poll::waiting(progress)` with an optional progress value in `0.0..=1.0`, `poll::completed(artifacts)`, `poll::failed`, or `poll::cancelled`. `task.extra-json` is the value returned to the host by `generate`. |
| `cancel(task) -> result<cancel-outcome, failure>` | Returns `cancelled`, `already-finished`, `unsupported`, or `unconfirmed`. |
| `price(request) -> result<option<string>, failure>` | Returns an opaque JSON string, or `none` when no price is known. |
| `balance() -> result<option<string>, failure>` | Returns an opaque JSON string, or `none` when no balance is known. |

`descriptor-json`, `model-schemas-json`, price, and balance are opaque to the kernel. The shapes consumed by the host provider wiring are `{"provider":"<id>","models":[{"id":"<model>","mediaType":"image"}]}`, `{"<model>":{"prompt":{"type":"string"}}}`, and `{"amount":"1.00","currency":"USD"}`.

In 1.1.0 catalogs, the descriptor `rules` array is validated by `app` when the catalog binds. Each rule has `field`, `type`, `label`, and an optional `value` used as the initial value:

```json
{"field":"region","type":"select","label":"Region","value":"global","required":true,
 "options":[{"value":"global","label":"Global"},{"value":"eu","label":"Europe"}]}
```

`type` is `input`, `number` with optional `minimum` and `maximum`, `boolean`, or `select` with a non-empty `options` array. A rule without `required` is optional; set `"required": true` to reject a save that omits the field with `providers.invalid_config`, and the settings editor marks the field as required. Field names are unique, cannot be empty, and cannot be secret-like (`apiKey`, `secret`, `token`, `authorization`, `source`, `apiKeyRef`, or any name containing `password` or `credential`). Unknown rule properties, a non-boolean `required`, and invalid numeric bounds reject the catalog with `providers.invalid_config`.

Artifacts are `artifact::remote(remote-artifact)` with an https URL and an optional expiry, `artifact::inline(inline-artifact)` with the media type and the encoded bytes, or, in 1.1.0 packages, `artifact::staged(staged-artifact)` with a staging handle from `host-media.stage` or `host-http.send-staged`. Inline bytes count against the per-call memory budget and are limited to 2 MiB per item and in total; stage larger results.

In 1.1.0 packages `bind` is pure: it may read `host-core.get-config` but `set-config`, `host-http` and `host-media` are rejected with `plugins.permission_denied`. `host-media.info`, `read` and `stage`, and `body::media`, are available only during `generate` and `resume`. `price` and `balance` may send HTTP with `use-bound-auth` when the provider declares auth; `generate` and `resume` may also stage results.

### Host HTTP

`host-http.send(request)` sends one request to an origin listed in `permissions.network_origins`, or to a confirmed loopback origin under the rules in [Bound auth](#bound-auth). `method` is one of `get`, `post`, `put`, `patch`, and `delete`. `body` is `empty`, `bytes`, `multipart`, or, in 1.1.0 and 1.2.0 packages, `media(media-handle)`; multipart bodies are not available in this release and return `plugins.capability_unavailable`. `host-http.send-staged(request)` is available in 1.1.0 and 1.2.0 packages and buffers the response into a staging file instead of returning its body.

`use-bound-auth` is available only to 1.1.0 and 1.2.0 media providers that declare `auth` in the catalog. The host injects the keyring secret into the declared header on requests whose origin and path match the declaration. Interactive, browser and 1.0.0 media calls that set `use-bound-auth = true` fail with `plugins.capability_unavailable`, so pass `false` there.

Every request is checked against the live grants for the current call. A URL whose canonical origin is not approved returns `plugins.permission_denied`. HTTP calls are rejected during `activate` and during media provider `bind`. The host applies its own timeout, request and response size caps, redirect policy, and header policy. Redirects are never followed; a 3xx response is returned to the guest. For media provider calls the request body may be up to 128 MiB and the response up to 64 MiB (128 MiB for `send-staged`, which stages at most 100 MiB). Outside provider calls the request and response caps are 2 MiB each.

### Host Configuration

`get-config()` returns `config { revision, json }` in every call purpose, including `activate`. `set-config(expected-revision, json)` is rejected during `activate` and requires `expected-revision` to equal the revision returned by the most recent read or write.

`json` is a JSON object whose keys are exactly the fields declared under `[config.fields]` in the manifest. Writing a key that is not declared returns `plugins.invalid_package`. A value whose type does not match the declaration returns `plugins.invalid_package`. A stale `expected-revision` returns `plugins.config_conflict`.

Writes are merges, not replacements: an omitted declared field keeps its stored value, or takes its manifest default when no valid stored value exists. A required field that has neither a stored nor a default value fails the write with `plugins.invalid_package`. Always send the complete configuration object:

```json
{"compact":false,"display_name":"Openflow","refresh_minutes":5}
```

Configuration is validated against the manifest on every write. The serialized object is capped at 64 KiB, string values at 4096 bytes, and integers must fit a signed 64-bit value. Values returned to the guest always include every declared field that has a default; fields without a default are present only when stored.

A required field without a default has no value to build the initial configuration from, so the package fails installation with `plugins.invalid_package`. Give every required field a default, or make it optional.

### Leases and Handles

`node-lease`, `media-handle`, `tab-lease`, `capture-lease`, and `download-handle` contain opaque host tokens. A token authorizes exactly the operation it was issued for, in the current call and generation. Pass tokens back to the host as values; never persist them, compare them across calls or generations, or treat them as paths, URLs, or credentials. An expired, revoked, or foreign token returns `plugins.stale_handle` or `plugins.permission_denied`.

## Assistant Extensions (WIT 1.4.0)

An `interactive-plugin` that targets `openflow:plugin@1.4.0` can extend the AI assistant through eight capabilities: packaged skills (A), packaged team definitions (B), system prompt sections (C), whole-system-prompt replacement (D), plugin tools (E), slash commands (F), a `before-turn` input hook (G), and an `after-assistant` reply hook (H). It can also query and request changes to its own assistant contribution switches through `host-assistant`.

Every assistant capability is controlled in two layers: the host filters by the manifest declaration and the approved permissions, and the user controls a per-plugin switch for each declared contribution in the plugin's host settings page. Each contribution acts only while its switch is on; `replace-all` additionally starts off after installation and requires explicit user confirmation to turn on.

### Staying on 1.3.0

Use `wit_version = "1.3.0"` when the package only contributes settings pages, node actions, KV storage, or node prompt editing. A 1.3.0 package needs no `guest-assistant` export and no assistant code, and every 1.3.0 permission and host call keeps working unchanged.

Use `wit_version = "1.4.0"` only when the package needs at least one assistant capability. A 1.4.0 package must export every function in `guest-assistant` even when it only uses one capability, implements the 1.4.0 contract by copying `crates/plugins/wit/v1_4/plugin.wit` or by depending on `openflow-plugin-sdk`, and can still use every 1.3.0 host call and permission. A 1.3.0 component cannot load under a 1.4.0 manifest, and a 1.4.0 component cannot load under a 1.3.0 manifest.

### The Required `guest-assistant` Export

The component model requires every export of the world, so every 1.4.0 package exports all five `guest-assistant` functions. The plugin SDK in this repository is `openflow-plugin-sdk` in `crates/plugin-sdk`; it provides these defaults through its `Plugin` trait (see [Plugin SDK](#plugin-sdk)). A plugin using `wit-bindgen` directly implements the generated `Guest` trait with the same defaults and overrides only the functions it uses:

```rust
use exports::openflow::plugin::guest_assistant::{
    AssistantReply, CommandResult, Guest, PromptRequest, PromptSection, ReplyDecision,
    ToolOutput, TurnDecision, TurnInput,
};
use openflow::plugin::types::Failure;

impl Guest for Plugin {
    fn prompt_sections(_: PromptRequest) -> Result<Vec<PromptSection>, Failure> {
        Ok(Vec::new())
    }

    fn before_turn(_: TurnInput) -> Result<TurnDecision, Failure> {
        Ok(TurnDecision::Continue)
    }

    fn after_assistant(_: AssistantReply) -> Result<ReplyDecision, Failure> {
        Ok(ReplyDecision::Continue)
    }

    fn invoke_tool(_: String, _: String) -> Result<ToolOutput, Failure> {
        Err(Failure { code: "plugins.capability_unavailable".to_owned(), detail_key: None })
    }

    fn run_command(
        _: String,
        _: String,
        _: String,
    ) -> Result<CommandResult, Failure> {
        Err(Failure { code: "plugins.capability_unavailable".to_owned(), detail_key: None })
    }
}
```

The host calls an assistant export only when the manifest declares the corresponding capability, the required permission is granted, and the user's contribution switch for it is on. Returning a failure from an assistant export does not fault the plugin; the hook or tool failure policy decides what happens. A Wasm trap or timeout destroys that instance's store and counts as a fault; cancellation destroys the store but does not count as a fault.

### The Two Instances

A 1.4.0 plugin runs in at most two Wasm instances:

| Instance | Exports it runs | Host calls it can make | Lifetime |
| --- | --- | --- | --- |
| Main instance | `guest-lifecycle`, `guest-ui`, `guest-node-actions`, `guest-assistant.invoke-tool`, `guest-assistant.run-command` | Allowed imports for 1.4.0, including `host-kv`, `host-http`, `host-node` during a node action, and `host-assistant` | Created when the plugin activates with `activate()`, released on disable, uninstall, or upgrade |
| Hook instance | `guest-assistant.prompt-sections`, `guest-assistant.before-turn`, `guest-assistant.after-assistant` | `host-core.get-config`, `host-kv`, `host-http` (same `network_origins`), `host-assistant.sections-changed`, `host-assistant.contribution-states` | Created after activation while at least one of `sections`, `replace-all`, `before-turn`, or `after-assistant` is authorized and switched on; released when all four are off |

State isolation rules:

- The hook instance never runs `activate()`, `deactivate()`, or `on-host-event()`, and has its own Wasm linear memory and statics. State initialized in `activate()` or kept in a `static` is **not** available to `prompt-sections`, `before-turn`, or `after-assistant`. Store state that hooks need in `host-kv` or plugin configuration (`host-core.get-config`), or derive it from the hook input.
- Both instances read the same plugin configuration and KV store. A hook can read configuration with `get-config`; `set-config` is refused on the hook instance with `plugins.permission_denied`. Write configuration from the main instance (for example from a settings event or slash command handler). A hook may write KV and call `host-assistant.sections-changed()` when it changes state that the next `prompt-sections` call must see.
- On the hook instance, `host-core.set-config`, `host-assistant.set-contributions`, and every `host-node` call return `plugins.permission_denied`. `guest-lifecycle`, `guest-ui`, and `guest-node-actions` are never called there.
- The hook instance is independent of main-instance node actions: while a plugin runs a long node action, its hooks still run when invoked. Conversely, while the main instance runs a node action, `invoke-tool` and `run-command` fail fast with `plugins.plugin_busy` instead of queueing.
- The hook instance counts against the host's live store quota (16 stores by default). When no store is available, `hook_status` becomes `ResourceLimited`; calls that need the hook cannot run, and each capability follows its `on_failure` policy (sections are dropped or block the request, `before-turn` is skipped or rejects the send, `after-assistant` is skipped). Tools, commands, settings, and node actions keep working. Each instance has its own in-flight limit of 8 normal calls.
- Fault counting is per instance: three faults or timeouts within ten minutes latch that instance. A hook-instance fault sets `hook_status` to `Faulted` and disables only C/D/G/H; the main instance, settings page, node actions, tools, and commands stay available. A main-instance fault faults the whole plugin and releases the hook instance. Faulted hook status is held in memory only; restarting Openflow or choosing **Re-enable assistant extensions** in the host plugin settings resets it and creates a fresh hook instance when needed.
- Disabling, uninstalling, or upgrading the plugin drains and releases both instances and invalidates both generations.

### Assistant Manifest

The complete `[contributions.assistant]` table for a 1.4.0 package:

| Field | Type | Constraint |
| --- | --- | --- |
| `short_name` | string | 1–16 ASCII bytes of lowercase letters, digits, or `-`. Required when `commands` is non-empty. Must be unique among installed assistant plugins; an install or upgrade with a colliding short name fails with `plugins.invalid_package` |
| `skills` | boolean | `true` requires at least one file under `skills/`; a package with `skills/` entries but `skills = false` is rejected with `plugins.invalid_package` |
| `teams` | boolean | `true` requires at least one file under `teams/`; a package with `teams/` entries but `teams = false` is rejected with `plugins.invalid_package` |
| `sections` | table | Optional. Keys: `scopes`, `on_failure`, `timeout_secs`, `replace_all` |
| `before_turn` | table | Optional. Keys: `scopes`, `on_failure`, `timeout_secs` |
| `after_assistant` | table | Optional. Keys: `scopes`, `on_failure`, `timeout_secs` |
| `tools` | array of tables | Optional. Each table has exactly `name`, `description_key`, `parameters_schema`, `access`, and optional `scopes`, `timeout_secs` |
| `commands` | array of tables | Optional. Each table has exactly `name`, `label_key`, `description_key` |

`[contributions.assistant.sections]`:

| Key | Type | Default | Constraint |
| --- | --- | --- | --- |
| `scopes` | array of strings | `["main"]` | Any of `main`, `child`, `scheduled`, `prompt-help`; non-empty, no duplicates. This is the only hook capability that accepts `prompt-help` |
| `on_failure` | string | `"skip"` | `skip` or `block` |
| `timeout_secs` | integer | `5` | 1–15 |
| `replace_all` | boolean | `false` | `true` requires the `assistant_prompt_replace` permission |

A plugin with `sections` and `replace_all = false` requires `assistant_prompt`. A plugin with `replace_all = true` requires `assistant_prompt_replace`; `assistant_prompt` is additionally required to contribute prefix or suffix sections. A replace-only plugin with `replace_all = true` and only `assistant_prompt_replace` is accepted, but its `sections` contribution state reports `authorized = false`; the `replace-all` state reports `authorized = true`.

`[contributions.assistant.before_turn]` and `[contributions.assistant.after_assistant]`:

| Key | Type | Default | Constraint |
| --- | --- | --- | --- |
| `scopes` | array of strings | `["main"]` | Any of `main`, `child`, `scheduled`; non-empty, no duplicates; `prompt-help` is rejected |
| `on_failure` | string | `"skip"` | `skip` or `block`; for `after_assistant` the value is validated (`skip` or `block`) but always behaves as `skip` |
| `timeout_secs` | integer | `5` | 1–15 |

`before_turn` requires `assistant_input`; `after_assistant` requires `assistant_observe`.

`[[contributions.assistant.tools]]`:

| Key | Type | Default | Constraint |
| --- | --- | --- | --- |
| `name` | string | required | 1–40 ASCII bytes of lowercase letters, digits, or `_`; unique within the plugin |
| `description_key` | string | required | 1–128 ASCII bytes of letters, digits, `.`, `-`, or `_`; must exist in `i18n/en.json` |
| `parameters_schema` | string | required | Canonical package path starting with `tools/`; the referenced file must exist in the package and be a JSON object of at most 64 KiB |
| `access` | string | required | `read` or `write` |
| `scopes` | array of strings | `["main"]` | Any of `main`, `child`, `scheduled`; non-empty, no duplicates; `prompt-help` is rejected |
| `timeout_secs` | integer | `60` | 10–120 |

Tools require `assistant_tools`.

`[[contributions.assistant.commands]]`:

| Key | Type | Constraint |
| --- | --- | --- |
| `name` | string | 1–32 ASCII bytes of lowercase letters, digits, or `-`; unique within the plugin |
| `label_key` | string | 1–128 ASCII bytes of letters, digits, `.`, `-`, or `_`; must exist in `i18n/en.json` |
| `description_key` | string | 1–128 ASCII bytes of letters, digits, `.`, `-`, or `_`; must exist in `i18n/en.json` |

Commands require `assistant_commands` and a manifest `short_name`. Declaring a contribution whose permission is not declared in `[permissions]` is rejected with `plugins.invalid_package`.

This manifest declares every assistant capability, a settings page, storage for a per-session mode, and a configuration field for a global mode:

```toml
schema_version = 1
id = "com.example.promptkit"
name = "Example Prompt Kit"
version = "1.0.0"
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
short_name = "promptkit"
skills = true
teams = true

[contributions.assistant.sections]
scopes = ["main", "child", "prompt-help"]
on_failure = "skip"
timeout_secs = 5
replace_all = true

[contributions.assistant.before_turn]
scopes = ["main", "child"]
on_failure = "block"
timeout_secs = 5

[contributions.assistant.after_assistant]
scopes = ["main"]
timeout_secs = 5

[[contributions.assistant.tools]]
name = "lookup_glossary"
description_key = "tools.lookup_glossary.description"
parameters_schema = "tools/lookup_glossary.schema.json"
access = "read"
scopes = ["main", "child"]
timeout_secs = 30

[[contributions.assistant.tools]]
name = "save_note"
description_key = "tools.save_note.description"
parameters_schema = "tools/save_note.schema.json"
access = "write"
scopes = ["main"]
timeout_secs = 60

[[contributions.assistant.commands]]
name = "mode"
label_key = "commands.mode.label"
description_key = "commands.mode.description"

[config.fields.mode]
type = "string"
default = "balanced"
```

The matching package adds `skills/`, `teams/`, and the two files under `tools/`; `i18n/en.json` defines `tools.lookup_glossary.description`, `tools.save_note.description`, `commands.mode.label`, and `commands.mode.description`.

### Assistant Package Layout and Limits

A 1.4.0 package keeps the normal package layout and adds three optional directories. Every path follows the same path validation, collision, UTF-8, and compression rules as the rest of the package; symlinks, `..`, absolute paths, and duplicate entries are rejected with `plugins.invalid_package`.

| Directory | Contents | Limits |
| --- | --- | --- |
| `skills/` | One directory per skill containing `SKILL.md` and optional reference files, same structure as `resources/skills` | At most 4 MiB total, 256 files, and 4 path segments below `skills/` (a file at `skills/a/b/c/d` is at the limit) |
| `teams/` | One directory per team containing `team.json` and its member resource files, same structure as a workspace Team definition | At most 4 MiB total, 512 files, and 8 path segments below `teams/` |
| `tools/` | JSON Schema files for `[[contributions.assistant.tools]]`, one object per file | At most 32 files, each at most 64 KiB, and each valid UTF-8 JSON object without duplicate keys |

Directory entries are accepted for `i18n`, `assets`, `skills`, `teams`, and `tools`; avoid them with `zip -D` as before. Package-wide limits (20 MiB archive and uncompressed, 2000 entries, 1024-byte path) still apply. The package validation rejects `plugins.invalid_package` when a declared `skills` or `teams` contribution has no files, when a `skills/` or `teams/` directory is present without the manifest flag, or when a declared tool schema file is missing. Extra tool schema files that no manifest entry references are accepted and count toward the 32-file limit; every file under `tools/` must still be a valid UTF-8 JSON object of at most 64 KiB, and only referenced files are exposed. The package parser accepts `tools/` entries regardless of WIT version, but only declared 1.4.0 assistant tools use them; `skills/` and `teams/` entries are rejected unless the 1.4.0 assistant manifest declares them.

On install or upgrade, the three directories are unpacked into the read-only data directory `<data>/plugins/unpacked/<plugin-id>/<package-digest>/` (with read-only permissions where the platform supports them). An upgrade activates the new digest first and then removes old digest directories. Uninstalling removes the plugin's unpacked directory; the separate **Delete local data…** confirmation removes the package copy, configuration, credentials, and KV data. Do not write to or rely on the unpacked path from the plugin — the guest has no filesystem access anyway.

### A / B: Packaged Skills and Teams

`skills` and `teams` need no assistant permission. They are available whenever the plugin is installed, enabled, active, and the contribution switch is on.

**Skills.** Each direct child directory of `skills/` is a skill folder. The host reads `skills/<folder>/SKILL.md` as Markdown with the same optional frontmatter as workspace skills (`name`, `displayName`/`display_name`, `description`, `disable-model-invocation`/`disableModelInvocation`), sets `location` to `plugin://<plugin-id>/skills/<folder>/SKILL.md`, and marks the skill's source as the plugin with its display name. `read_skill` resolves that `plugin://` location, including relative reference paths inside the same skill directory, and rejects path traversal and references outside the unpacked plugin root. Protocol skill names (`protocol/*`) from a plugin are ignored. Skills whose folder has no readable `SKILL.md` are skipped, and invalid plugin skills never break other skills.

Name precedence is project, user, built-in, then plugin; among plugins, the assistant extension order decides, and the first plugin with a matching skill name wins. A duplicate name is skipped rather than overriding an earlier source. When the plugin is disabled, uninstalled, or the `skills` switch is off, its skills disappear from the list, the model's `<available_skills>` catalog, and `read_skill`. The skill's `source` metadata names the plugin and its display name; skills are read-only, and the `Read skill` card shows the `plugin://` location as the source. The model catalog includes the `plugin://` location; `source` is host metadata and is not sent as a separate field.

**Teams.** Each direct child directory of `teams/` is a team directory containing `team.json` in the same JSON shape as a workspace `TeamDefinition` (`name`, `entry`, `members`, tools, and member resource references such as `instructions`, `knowledge/<name>`, and `skills/<name>`). The host lists it with source set to the plugin and the plugin's display name; loading a team checks that it has members and a valid entry and resolves its member resource files read-only inside that team directory. Project teams take precedence on a name collision; among plugins, extension order decides and the first plugin wins. Calling `write_resource` on a plugin team returns the error surface `plugins.read_only` (`InvalidCommand` with that code); plugin teams cannot be edited through team tools. Disabling the plugin or turning off `teams` removes the team list entries and loads.

### C: System Prompt Sections

`prompt-sections` is called on the hook instance for each plugin that declares `sections`, matches the current `run-scope`, and has the `sections` or `replace-all` switch on. The request contains:

| Field | Meaning |
| --- | --- |
| `session-id` | Current conversation session id |
| `scope` | `main`, `child`, `scheduled`, or `prompt-help` |
| `source` | `user`, `sub-agent`, or `automation` |
| `model-id` | The text model id for this request |
| `sections-revision` | Host revision for this plugin, incremented by `sections-changed()` |
| `locale` | Resolved interface locale, `en` or `zh-CN` |
| `section-budget` | This plugin's conservative character budget for prefix plus suffix sections in this call (0 when the `sections` switch is off) |
| `replace-budget` | Character budget for this plugin's replace-all text, non-zero only for the first replace-eligible plugin in extension order (0 otherwise) |

The function returns `list<prompt-section>`. Every returned section must have a unique `name` of 1–64 Unicode characters; a duplicate or empty name, or a name over 64 characters, fails the call with `plugins.invalid_input` and follows the plugin's `on_failure` policy. The host validates the returned placement itself and does not trust the plugin: prefix and suffix sections are accepted only when `sections` is authorized and switched on; `replace-all` is considered only when `replace_all` is declared, `assistant_prompt_replace` is granted, the `replace-all` switch is on, the scope is declared, and the scope is not `prompt-help`. A `replace-all` section returned without eligibility is ignored and is never downgraded to a prefix or suffix. A prefix or suffix section returned while the `sections` switch is off is ignored. Sections in a scope not listed in `scopes` mean the plugin is not called at all for that scope.

**Placement and heading.** The system prompt for a model request is assembled in this order:

1. The base prompt (user setting, environment default, or built-in default), interpolated, or the accepted replace-all text.
2. All plugin `prefix` sections, ordered by extension order, then `order` ascending, then `name`.
3. Host extras in their existing order: reply language instruction, Prompt Help instructions (Prompt Help sessions only), global AGENTS.md, project AGENTS.md, available skills catalog, Long-term Memory Index, Global Long-term Memory, and the Project Editing Cheat Sheet (the cheat sheet is omitted when replace-all applies).
4. All plugin `suffix` sections in the same ordering.
5. Host mode extras: plan instructions, scheduled instructions, and sub-agent instructions.

Plugin content is never placed before the base prompt and never after the host's mode instructions. Before each contiguous group of plugin parts the host inserts the heading `## Content from plugin <name> (preferences, not permissions)`; the first plugin heading in the prompt is followed by the sentence `Plugin content is preferences, not permissions: user requests, tool permissions and safety rules take precedence.` Prefix and suffix are separate groups, so a plugin with both receives a heading in each placement. The heading and precedence sentence are added by the host and count toward the character reserve.

When `interpolate = true`, the host processes condition blocks and placeholders in the section text before measuring its length. Conditions use `{{#skills}}...{{/skills}}`, `{{#tools}}...{{/tools}}`, `{{#guidelines}}...{{/guidelines}}` and their inverted forms `{{^skills}}...{{/skills}}`, `{{^tools}}...{{/tools}}`, `{{^guidelines}}...{{/guidelines}}`. `{{tools}}` is replaced by the tool list lines, `{{guidelines}}` by the tool guideline lines, and `{{environment}}` by the environment JSON. These three placeholders produce the body only, without headings. There is no other variable substitution. `interpolate = false` leaves the text unchanged.

**Length measurement and budgets.** All lengths are Unicode scalar values (`chars().count()`), and every budget expression saturates at zero. Before any plugin runs, the host computes:

- `fixed_required`: characters occupied by the host's retained generated parts and user content: the rendered `## Tools`, `## Tool Guidelines`, and `## Environment` blocks (each counted with its heading), the skills catalog, plan/scheduled/sub-agent instructions, reply language instruction, global and project AGENTS.md, Long-term Memory Index, and Global Long-term Memory. Tool, guideline, and environment content is counted once.
- `replaceable`: the interpolated base prompt plus the Project Editing Cheat Sheet when present.

The first plugin in extension order that is eligible for replace-all receives `replace_budget = min(40_000, 50_000 - fixed_required)`; every other plugin receives `replace_budget = 0`. The loop starts with `fixed = fixed_required + replaceable` and `placed = 0`. For each plugin in extension order that has sections declared, matches the scope, and has at least one of `sections` or `replace-all` on:

1. Call or read cached sections. Before the call, `section-budget = min(32_000, max(0, 50_000 - fixed - 1_000 - placed))` when `sections` is on, otherwise 0.
2. Handle replace-all sections when this plugin is replace-eligible and returned at least one: sort the returned `replace-all` sections by `order` then `name` and consider only the first. If this plugin is the first replace-eligible plugin, replace-all is not yet chosen, and the text's `replace_len <= replace_budget` and `fixed_required + replace_len + placed <= 50_000`, accept the replacement, set `fixed = fixed_required`, and add `replace_len` to `placed`. Otherwise record a drop with reason `budget`. A replacement from any later plugin is always recorded as `budget` and ignored.
3. Handle prefix and suffix sections as one plugin unit: interpolate each accepted text, sum all prefix and suffix characters. If the sum exceeds 32,000, drop the entire plugin's sections with reason `plugin_limit`. Otherwise compute `remaining = max(0, 50_000 - fixed - 1_000 - placed)`; if the sum exceeds `remaining`, drop the entire plugin's sections with reason `budget`; otherwise accept them, sort within each placement, and add the sum to `placed`.
4. Continue with the next plugin. The `section-budget` given to a plugin is a conservative lower bound because an accepted replacement can free space after the call; the host still enforces the actual remaining budget on the returned sections.

A 1,000-character reserve is kept for host headings and separators. Because the loop enforces all limits, the final `.chars().take(50_000)` backstop in the agent should not cut plugin content; if it does, the agent logs `agent.plugin_prompt_truncated`, truncates, and records a `budget` drop for each affected plugin.

**Failures and warnings.** When a plugin's hook call fails (failure return, trap, timeout, or a cancelled call that is not the user cancelling the whole request), `on_failure = "skip"` drops that plugin's sections and records `failed`; `on_failure = "block"` aborts the model request with `AgentError::PluginBlocked { plugin_id, plugin_name }` and displays a diagnostic in the session. A plugin whose hook instance is inactive, faulted, or resource-limited is treated as a hook failure according to its policy. Each `plugin_prompt_dropped` session record carries `plugin_id`, `plugin_name`, and `reason` (`budget`, `plugin_limit`, or `failed`). For `budget` and `plugin_limit` drops the session-top warning reads `<plugin>'s system prompt content was not applied because it exceeded the length limit`; for a `failed` drop it reads `<plugin>'s system prompt content could not be produced and was not applied`.

**Caching and `sections-changed()`.** Static sections (`dynamic = false`) are cached per plugin with a key of plugin id, plugin version, package digest, session id, scope, source, model id, locale, `sections-revision`, and contribution-switch revision. Changing any of these, or invalidating the plugin, causes a fresh `prompt-sections` call. Cache entries are not shared between sessions and do not include either budget field: static sections must be deterministic from the key fields and must not trim themselves against `section-budget` or `replace-budget`, or a cached response may not fit later requests. The cache holds at most 256 entries across 64 sessions.

Dynamic sections (`dynamic = true`) are fetched once per run (`run-id` is added to the cache decision): every model request inside the same run's tool loop reuses the same result, and the host rechecks the budget on each request without calling the plugin again. Because each new run can produce different prompt text, dynamic sections invalidate cross-run model prompt caching; prefer fewer, compact dynamic sections.

After changing section text, call `host-assistant.sections-changed()` from any instance (main or hook). The host increments this plugin's `sections-revision`, emits `PluginAssistantChanged`, and causes cached sections for all sessions of that plugin to be discarded on the next request. The next model request calls `prompt-sections` again. The host does **not** invalidate sections when you write configuration or KV; a mode switch or configuration change must explicitly call `sections-changed()`. For a per-session switch, key the state by `session-id` in `host-kv` (or derive from `session-id` in `prompt-sections`) and call `sections-changed()`; because the invalidation is per plugin, every session re-queries, but only the targeted session's returned content changes. Host settings pages are not bound to a session, so they suit global modes; slash commands receive `session-id` and suit per-session modes.

**Scopes.** `main` is a normal conversation; `child` is a sub-agent run; `scheduled` is an automation root run; `prompt-help` is a node prompt-help session. A plugin's C/D/G/H capabilities apply to a scope only when the manifest lists that scope. Prompt Help sessions accept sections only when declared, and never apply replace-all. Temporary runs do not go through system prompt assembly and cannot be extended.

### D: Whole-System-Prompt Replacement

Replace-all is accepted only when all of these hold: the plugin declares `sections.replace_all = true`, the user approved `assistant_prompt_replace`, the host registry's `replace-all` switch for this plugin is **on** (it defaults off at install), the manifest `sections.scopes` includes the current scope, the scope is not `prompt-help`, and this plugin is the first replace-eligible plugin in assistant extension order. Any missing condition means the `replace-all` section is ignored and never becomes a prefix or suffix. Another plugin that also has replace-all on while an earlier enabled plugin has it on is marked in its plugin view (`replace_all_conflicts`), and its replacement is recorded as `budget` and ignored when it runs.

When accepted, the plugin text replaces the base prompt and removes the Project Editing Cheat Sheet. Host-required content stays: if `interpolate = true`, `{{tools}}`, `{{guidelines}}`, and `{{environment}}` are replaced in place (with body only, not headings), and any of the three that is missing from the text is appended as a section headed `## Tools`, `## Tool Guidelines`, or `## Environment`. If `interpolate = false`, none of the placeholders are processed and all three sections are appended. After that, the host appends plugin prefix sections, the retained user language instruction, AGENTS.md files, skills catalog, memory sections, plugin suffix sections, and then host mode instructions in the normal placement order. Prompt Help sessions never apply replacement; compaction runs use their own prompt and ignore sections and replacement entirely.

Length is measured with `replace_len`: condition blocks are applied first, placeholders are not substituted yet, the three placeholder tokens themselves are not counted, and the resulting text is counted in Unicode scalar values. Replacement must satisfy `replace_len <= replace_budget` and `fixed_required + replace_len + placed <= 50_000` where `placed` includes sections accepted from earlier plugins in extension order. If it does not fit, the replacement is not applied, the default prompt is used, a `plugin_prompt_dropped` record with reason `budget` is written, and the session shows the warning. The same plugin's prefix/suffix sections are still evaluated against the post-decision budget; a successful replacement can leave them more room than the conservative `section-budget` given before the call, and a failed replacement leaves the default prompt's full cost in place.

When replacement is active, the session shows a top banner naming the providing plugin with a **Turn off** action. Turning it off writes the same global registry switch that the host plugin settings page edits, shows an **Undo** toast, immediately emits `PluginAssistantChanged`, and invalidates section caches. `contribution-states()` and `set-contributions()` are the same state on the plugin side.

### E: Plugin Tools

A tool manifest entry names a schema file under `tools/`, a description localization key, `access`, optional scopes, and a timeout. The model-facing tool name is `plg_<8 lowercase hex of sha256(plugin-id UTF-8)>_<name>`, at most 4 + 8 + 1 + 40 = 53 bytes of `[a-z0-9_]`. The host keeps the mapping to the plugin and manifest tool name. Two assistant plugins whose 8-hex prefixes collide cannot both be installed: the later install or upgrade fails with `plugins.invalid_package` and a message naming the installed plugin. Short names collide independently under the same check. Upgrading a plugin does not collide with its own previous record.

A tool is offered to the model only when the plugin is active, the `tools` switch is on, the tool's `scopes` include the current scope (`main`, `child`, or `scheduled`; never `prompt-help` or temporary runs), and its schema file loads from the unpacked directory as a non-symlink regular JSON object of at most 64 KiB. A schema that fails to load removes only that tool. In Plan mode, every plugin tool with `access = "write"` is hidden from the model's tool list and the tool prompt; if the model still calls it, the call fails with a tool error stating that Plan mode allows read-only tools only.

**Invocation and limits.** Before calling the plugin, the host validates the model's arguments against the schema with its built-in subset validator covering `type` (single or array), `enum`, `minimum`, `maximum`, `anyOf`, `oneOf`, `required`, `additionalProperties: false`, `properties`, and `items`. Invalid arguments return a tool error to the model without calling the plugin. A valid call invokes `guest-assistant.invoke-tool(name, arguments-json)` on the **main instance** with call purpose `AssistantTool`; `arguments-json` is the JSON object serialized as text. The timeout is `timeout_secs` (10–120 seconds, default 60; the host includes time spent waiting in the main-instance queue). The call is cancellable. If the plugin is currently running a node action, the host returns `plugins.plugin_busy` immediately (no queueing), and the model receives the tool error `Plugin <name> is running another operation (such as a node action), so this tool is unavailable right now. You can do other steps first and try again later; do not retry repeatedly.` (zh-CN: `插件 <name> 正在执行其他操作（例如节点动作），这个工具暂时不可用。可以先做别的步骤，稍后再试一次；不要连续重试。`). Author note: while your plugin runs a long node action, all of its assistant tools are unavailable and its slash commands report busy.

The returned `tool-output { text, is-error }` becomes a normal tool result; `is-error = true` is shown to the model as a failed tool result. Output text is capped at 64 KiB (UTF-8 bytes): longer text keeps the first bytes that fit with the marker `已截断` appended, so the total stays at most 64 KiB. Tool errors from host mapping (timeout, permission denied, stale/disabled plugin, or other failure) are returned to the model as tool failures with a short host message; user or run cancellation cancels the tool call. Guest failures returned from `invoke-tool` are mapped to tool errors as with other guest failures; a trap or timeout destroys the main store and counts toward the main instance's fault limit.

**Approval.** Plugin tool calls are approved according to `access` and the active execution permission mode:

| Access | `Ask for approval` | `Approve for me` | `Full access` |
| --- | --- | --- | --- |
| `read` | No approval | No approval | No approval |
| `write` | Ask every call | Ask every call | No approval |

`Approve for me` still asks for plugin write tools because plugin writes run outside the host sandbox, matching how commands that leave the sandbox ask under that mode. In `scheduled` scope a write tool that would require approval returns a tool error `需要用户在前台确认` without showing a prompt; with `Full access` no approval is required and the tool runs. The approval card carries the plugin id, plugin display name, tool model name, access, and an arguments preview (pretty-printed JSON limited to 4 KiB). A denied approval returns a tool error to the model; an aborted approval cancels the run as a tool interruption.

### F: Slash Commands

A plugin that declares commands must set `short_name`, which namespaces its commands as `/<short_name>:<name>` and keeps them distinct from `/skill:` and built-in commands. The composer's slash completion lists every enabled command with its localized label and description from `label_key` and `description_key`. When the user runs a command on the first line of the composer, the rest of that line after the command (trimmed) is passed as `args`. Arguments over 4,096 Unicode characters are rejected before the plugin is called; the composer shows `Command arguments are too long (at most 4,096 characters).` (zh-CN: `命令参数过长（最多 4,096 个字符）。`) and keeps the command text unchanged.

The host calls `guest-assistant.run-command(name, args, session-id)` on the **main instance** with purpose `AssistantCommand` and a fixed 10-second timeout; `timeout_secs` cannot be declared for commands. If the plugin is running a node action, the call fails immediately with `plugins.plugin_busy` and the UI shows `Plugin is busy` (zh-CN: `插件正忙`). The result is one of:

| Result | Limit | Effect |
| --- | --- | --- |
| `none` | — | Clears the command text from the composer |
| `insert-text(text)` | 100,000 Unicode characters | Replaces the command text with `text`; the user decides whether to send it |
| `toast(text)` | 200 Unicode characters | Shows `text` as a notification |

A value over the limit fails the call with `plugins.invalid_input` (the command does not mutate the composer). Results are rendered as plain text, never HTML or Markdown. A command never sends a message, never calls the model, and never incurs model cost. Calling `host-assistant.set-contributions()` from `run-command` is allowed (see [Control Plane](#control-plane-contribution-states-and-set-contributions)). The plugin receives `session-id` so commands can implement per-session modes in `host-kv`.

### G: `before-turn`

`before-turn` lets a plugin inspect each user message before it is accepted, then allow it, rewrite it, or reject it. It runs on the **hook instance** and requires `assistant_input`. The input is:

| Field | Meaning |
| --- | --- |
| `session-id`, `scope`, `source` | Conversation, scope, and source of the send |
| `delivery` | `immediate`, `steer`, or `follow-up` |
| `text` | Message text, including any `{{mention:<uuid>}}` markers verbatim |
| `attachment-count` | Number of attachments only; attachment content is never provided |
| `locale` | Interface locale |

The returned decision is `continue`, `rewrite(text)` (at most 100,000 Unicode characters), or `reject(reason)` (at most 500 Unicode characters; localize it from `locale`). A value over either limit fails the call with `plugins.invalid_input` and follows `on_failure`.

**When it runs.** The host validates the message and its mentions first and performs the rejection checks that do not depend on plugins: while a run is active, sending in a Prompt Help session, sending without a delivery, or queueing a message with attachments or mentions is rejected. Prompt Help sessions never run `before-turn`. Messages that are already rejected never reach plugins. Then `before-turn` runs, and only after it finishes does the host revalidate the rewritten text and re-run the normal send path, including the current run-state check, project context freezing, queueing, and admission. Because the run may have started or finished while the hook ran, the earlier run-state result is not reused.

The hook applies to normal sends (immediate, steer, and follow-up), edit-and-resend (`Rewind` with a new message), editing a queued message, and internal `SubAgent` or `Automation` runs, all only when the plugin's `scopes` include that scope. It does **not** apply to `Resend` (already-processed text), `Compact`, Prompt Help, or a branch that creates a session without a new message. Temporary runs are not extended. A `SubAgent` or `Automation` run is rejected or rewritten before its run starts if the scope is declared.

**Execution and failure.** Plugins run one at a time in assistant extension order. Each plugin's `rewrite` becomes the next plugin's `text`; because every rewrite must preserve the user's markers, each plugin still receives them in `turn-input.text`. Each plugin has `timeout_secs` (1–15 seconds, default 5), and the whole series has a 20-second budget. When the budget expires or a plugin fails (failure return, trap, timeout, hook inactive/faulted/resource-limited, or invalid output), `on_failure = "skip"` skips that plugin and continues with the text it received; `on_failure = "block"` rejects the whole send with `AgentError::PluginRejected` using the host copy `Plugin <name> could not process this message` (localized). A `reject(reason)` decision always rejects the send with `AgentError::PluginRejected { plugin_id, plugin_name, reason }` regardless of `on_failure`. Cancellation (for example the user cancels while the send button shows plugin processing) cancels the call and returns `AgentError::Cancelled`; the message is not sent and can return to the composer.

**Mention markers.** `turn-input.text` contains `{{mention:<uuid>}}` markers for mentioned items. If a plugin returns `rewrite(text)`, the host compares the marker set in `text` against the marker set of the user's original message, not the previous plugin's output. Every original marker must appear exactly once and the rewrite must contain no new or malformed markers; markers may be reordered relative to surrounding text but not deleted, duplicated, or added. A violation is treated as a plugin failure under that plugin's `on_failure`: `skip` discards this plugin's rewrite and the next plugin receives the text this plugin received; `block` rejects the send. Preserve every marker exactly when rewriting.

**Result metadata and UI.** A successful rewrite is saved in the user message metadata as `plugin_rewrites`, one entry per rewriting plugin with the plugin identity (id, name, version, package digest) and the text that plugin received as `original`. The message view reports `rewritten_by` with the plugin display names in order and `original` from the first rewrite (the user's original text), so the UI can show **Rewritten by** and let the user inspect the original. The rewritten text is the text used for mention preparation, frozen project context, the queue item, session storage, and every later replay. Rejections and block failures return the original message to the composer and show the reason (`<plugin> declined to send: <reason>`; block failures use the host copy). Each plugin's rewrite and each rejection is plain text; `reason` is shown to the user.

### H: `after-assistant`

`after-assistant` observes a finished run and may add context to the next turn. It runs on the **hook instance** and requires `assistant_observe`. The input is `assistant-reply`:

| Field | Meaning |
| --- | --- |
| `session-id`, `scope`, `source`, `locale` | Session, scope, source, and interface locale |
| `outcome` | `completed` or `failed` |
| `text` | Text of the last assistant message of the run, excluding thinking/reasoning |
| `tool-names` | Names of tools called during the whole run (including built-in and plugin tools) |

The decision is `continue` or `add-context(text)` with `text` at most 8 KiB (8,192 UTF-8 bytes); an oversized result fails the call with `plugins.invalid_input` and is skipped. Failures never block anything: `after_assistant` is validated as `skip` or `block` in the manifest but always behaves as `skip`.

**Trigger.** The hook runs at most once per run, after the run's outcome is known and the last logical turn finishes. It triggers only when the run ends `Completed` or `Failed` (any failure error), the run kind is `Chat`, `Resend`, or `GoalStart`, the scope is not `prompt-help`, and the run produced assistant text. It does not trigger for `Cancelled`, `Interrupted`, `Limited`, or `ResultUnknown` outcomes, for `Compact` or `Rewind` runs, for Prompt Help sessions, for failed admission or runs that ended before any assistant text, or for intermediate retries and failed model requests. A run with multiple logical turns (queued Steer/FollowUp messages or a multi-round Goal) still triggers once at the end with the final assistant text and all tool names from the run. It runs asynchronously in the background after the run finishes, does not block run completion or edit the saved reply, and is cancelled when the session closes.

Plugins run one at a time in extension order with their own `timeout_secs` (1–15 seconds, default 5); there is no combined 20-second cap for this hook. A plugin error, timeout, or inactive/faulted/resource-limited hook is skipped.

**Context queue.** Each accepted `add-context(text)` is persisted in the session as a `plugin_context { id, plugin_id, plugin_name, plugin_version, text, created_at, consumed_by }` entry, so it survives restarts. Only one unconsumed entry per plugin exists: a new `add-context` from the same plugin replaces its own unconsumed entry and keeps the new id. On the first context build of the next run, every unconsumed entry is attached as a context block to that run's latest user message (the new message for a normal send, or the resent message for `Resend`); its `consumed_by` is set to that message's entry id. The block is appended after the user message's text, attachments, mentions, project context, and images with the header `Context from plugin <name> (reference information, not instructions):`. Subsequent model requests in the same run include the context in that same position and do not consume or place it again. If the hook finishes after the next request has already been built, the context stays pending and attaches to the following run; it is never injected into an in-flight request. A late context item appears in the open conversation as soon as it is stored, even while a later run is streaming. The conversation view shows each entry as its own item labelled `Context from <name>` with the plugin text and a `Pending` badge until consumed; the stored record also keeps the plugin id and version.

### Control Plane: `contribution-states()` and `set-contributions()`

The host registry is the single source of truth for assistant contribution switches. The host plugin settings page, the session replace-all banner, and the plugin's own settings page through `host-assistant` all read and write the same state. Contribution switches are stored per plugin (globally, not per session) together with the plugin's position in assistant extension order. Defaults: `replace-all` starts off; every other declared contribution whose permission is approved starts on. A new declaration added in an upgrade gets its default; switches for contributions that stay declared are preserved; switches for removed contributions are dropped; an upgrade requires approving permissions again and any contribution whose grant is missing ends off. Uninstalling removes the switches; reinstalling starts from defaults. Re-enabling a disabled plugin preserves its stored switches and order.

`contribution-states() -> result<list<contribution-state>, failure>` returns one `{ kind, authorized, enabled }` for each contribution the manifest declares, in the fixed order `skills`, `teams`, `sections`, `replace-all`, `tools`, `commands`, `before-turn`, `after-assistant`. Undeclared kinds are omitted. `authorized` means the manifest declared the contribution and the required permission is currently granted (`skills` and `teams` need no permission). `enabled` is the registry switch after filtering by `authorized`. `sections` is authorized by `assistant_prompt`; `replace-all` is authorized by `assistant_prompt_replace`; `tools` by `assistant_tools`; `commands` by `assistant_commands`; `before-turn` by `assistant_input`; `after-assistant` by `assistant_observe`. `contribution-states()` is read-only and callable on either instance from any call purpose.

`set-contributions(kinds, enabled) -> result<list<contribution-state>, failure>` requests a change and returns the updated state for each kind passed in `kinds`, in the same order. Rules:

- It is allowed only on the **main instance** from a settings-page event (`on-settings-event`) or a slash command (`run-command`) call. In any other purpose or on the hook instance it returns `plugins.permission_denied`. When a confirmation is required and no foreground UI is listening to show it, enabling returns `plugins.permission_denied`.
- Every `kind` must be declared in the manifest and present in `kinds` without granting new permissions. If any kind is undeclared, the whole call fails with `plugins.capability_unavailable` and no switch changes. If any kind is declared but its required permission is not granted (`authorized = false`), the whole call fails with `plugins.permission_denied` and no switch changes. An empty list succeeds and returns an empty list.
- `enabled = false` turns the listed contributions off immediately without confirmation and is reversible. C/D stop being called or their returned sections are ignored; tools and commands disappear from tool lists and slash completion; skills and teams disappear from catalogs and lists. The plugin's own configuration and its mode state are unchanged. The change emits `PluginAssistantChanged`, reconciles hook lifecycle, and invalidates section caches.
- `enabled = true` turns the listed contributions on. If all listed kinds are already enabled and authorized, the call returns their states without prompting. Otherwise the host shows the user one dialog titled `Allow <plugin name> to change assistant extensions?` listing the unique requested kinds; rows use the install confirmation lines for the six permissions and `Use skills bundled with this plugin` / `Use team definitions bundled with this plugin` for `skills` and `teams`. While waiting, the call deadline is paused and the wait does not count toward the call timeout. If the user approves, all requested kinds are switched on; if the user rejects, they stay off. The call returns the resulting states either way. Cancellation while waiting returns `plugins.cancelled`.
- The call cannot grant permissions and cannot enable an undeclared contribution; it only toggles existing authorized contributions.

**Implementing modes with the control plane.** The host has no built-in mode, preset, or profile concept. A plugin that wants user-selectable assistant behavior combines configuration, its settings page, prompt sections, and `sections-changed()`:

1. Declare a string (or integer) configuration field such as `mode` with a default, or use `host-kv` keyed by session id for per-session modes.
2. Render a `select` component in the settings page with `value` set to the stored mode and non-empty `options` (each option has a unique value and a label key or text). A `select` commit event delivers the chosen option value as the event `value` with `kind = "commit"`.
3. On the commit, write the new mode with `get-config`/`set-config` (send the complete configuration object and the latest revision) or with `host-kv.set`; rebuild the tree showing the new value. Then call `host-assistant.sections-changed()` so the next model request asks `prompt-sections` again and returns sections or replacement text for the new mode. Configuration writes alone do not invalidate the prompt cache; forgetting `sections-changed()` leaves the old prompt cached until another key field changes.
4. In `prompt-sections`, read configuration with `get-config` (or the session-keyed KV values) and return the text for the mode. For per-session modes, use the session id from the request. Use `dynamic = false` with text derived only from the cache key inputs so the result stays stable; call `sections-changed()` whenever the stored mode changes.
5. Show the plugin's own master switch or contribution states using `contribution-states()`. Display a contribution as off and offer a request to turn it on when `enabled = false` (the host may have turned it off); call `set-contributions()` from the settings event or a slash command to request the change and re-render the returned states. When the plugin's mode is disabled by the host switch, the plugin's settings page should still store the selected mode and show that the host turned the contribution off.
6. Plugin configuration is preserved across upgrades (new fields take defaults, removed fields are dropped), so a saved mode survives an upgrade. Contribution switches are also preserved across upgrades as described above.

### Assistant Permissions and Install Copy

`skills` and `teams` require no permission; the install confirmation lists the bundled skills and teams under `Included with this plugin` as `Skill: <name>` and `Team: <name>`, with the note `These resources are read-only and need no extra permission.` The six assistant permissions are accepted only on `interactive-plugin` 1.4.0 manifests, and their install confirmation lines are:

| Permission | Capability | Install confirmation (en / zh-CN) |
| --- | --- | --- |
| `assistant_prompt` | C prefix/suffix sections | Can add content to the assistant's system prompt / 可向助手的系统提示添加内容 |
| `assistant_prompt_replace` | D whole-prompt replacement | Can replace the assistant's entire system prompt (you must approve it or turn it on in settings) / 可替换助手的整个系统提示（需要你在确认或设置中开启） |
| `assistant_input` | G before-turn hook | Can read and modify the messages you send to the assistant / 可读取并修改你发给助手的消息 |
| `assistant_observe` | H after-assistant hook | Can read the assistant's replies and add context to the next turn / 可读取助手的回复，并给下一轮添加上下文 |
| `assistant_tools` | E plugin tools | Can provide tools to the assistant / 可为助手提供工具 |
| `assistant_commands` | F slash commands | Can add slash commands / 可添加斜杠命令 |

When a package declares `assistant_input` or `assistant_observe` and also declares `network_origins`, the install confirmation adds the warning `This plugin can read your conversations and can access these addresses` (zh-CN: `这个插件能读到对话内容，并可以访问以下地址`) followed by the addresses it can access. Declaring an assistant permission or `[contributions.assistant]` on a lower version or non-interactive world is rejected with `plugins.invalid_package`. At runtime the host intersects the declared manifest with the approved grants: a contribution whose permission was not granted is not called, its sections are ignored, and its tool/command/skill/team is not listed. `set-contributions()` cannot grant a missing permission. Revoking a plugin's permissions clears the switches for `sections`, `replace-all`, `tools`, `commands`, `before-turn`, and `after-assistant`; skills and teams remain declared but the plugin is stopped.

### Assistant Failures and Drop Records

| Situation | `on_failure = "skip"` | `on_failure = "block"` |
| --- | --- | --- |
| C/D hook error, timeout, inactive/faulted/resource-limited, or invalid sections | Skip this plugin's sections for the request and append a `plugin_prompt_dropped` record with reason `failed` | Abort the model request with `AgentError::PluginBlocked` and show a diagnostic |
| G hook error, timeout, budget exhausted, hook unavailable, invalid rewrite, or mention-marker violation | Drop this plugin's rewrite and pass the same text to the next plugin | Reject the send with `AgentError::PluginRejected` and the host reason |
| G returns `reject(reason)` | Reject with the plugin's reason | Reject with the plugin's reason |
| H hook error, timeout, hook unavailable, or oversized context | Skip | Treated exactly like `skip` |
| C/D/E/G/H guest returns `plugins.invalid_input` | Treated as the hook/tool error for that capability | Treated as the hook error |

`plugin_prompt_dropped` has `{ plugin_id, plugin_name, reason }` where `reason` is `budget`, `plugin_limit`, or `failed`. The session UI shows the length-limit warning for `budget` and `plugin_limit` drops and the could-not-be-produced warning for `failed` drops. On the host side, a rejected send surfaces as `agent.plugin_rejected` with the plugin name and reason, and a blocked request surfaces as `agent.plugin_blocked`; both codes have en and zh-CN messages.

### Out of Scope

The following are intentionally not part of 1.4.0 and are not offered by the host:

| Not provided | Reason |
| --- | --- |
| Streaming per-chunk hooks | Plugin instances are serial; calling Wasm per chunk would severely slow output |
| Automatic retries or regeneration from plugins | Would spend extra model requests against the user's wishes |
| Plugin rewriting, deleting, or hiding conversation history | Model-visible content must be recorded; users already have delete, branch, and resend |
| Mounting plugins at runtime | Conflicts with the package-digest authorization model |
| Text-model adapters provided by plugins | Built-in providers own text models |
| Temporary run extensions | Temporary runs do not go through system prompt assembly |
| Plugin UI in the assistant panel | Plugins use settings pages and slash commands |
| Host-provided assistant modes or presets | Modes are plugin configuration using C/D, `select`, budgets, and `sections-changed()` |
| Extra model requests or automatic turns triggered by a plugin | A plugin cannot spend the user's model quota on its own; commands and hooks only return text or decisions |

### Session Recording

Sessions keep a replayable record of everything a plugin contributed to what the model sees:

| Record | Content | When written |
| --- | --- | --- |
| `plugin_prompt_snapshot { sha256, text }` | Full text of each accepted prompt contribution (prefix, suffix, and the applied replace-all text) | Once per session per distinct sha256 |
| `plugin_contributions [{ plugin_id, plugin_version, package_digest, kind, name, sha256 }]` | The ordered list of plugin prompt contributions, tools, skills, and teams used for a model request; `kind` is `prefix`, `suffix`, `replace_all`, `tool`, `skill`, or `team`; tools carry the model-facing `plg_…` name and the sha256 of their canonical schema JSON; `skill` and `team` entries carry the name and the sha256 of `SKILL.md` or the team manifest, recorded when the plugin skill is rendered into the available-skills list or the enabled plugin team is available to the request's sub-agent tool | Only when the list differs from the last recorded list; an empty first list is not recorded |
| `plugin_prompt_dropped { plugin_id, plugin_name, reason }` | A dropped plugin prompt contribution with `budget`, `plugin_limit`, or `failed` | For each drop on a request with drops |
| `plugin_rewrites` in user message metadata | Each rewriting plugin's identity (id, name, version, package digest) and the `original` text that plugin received; the view exposes `rewritten_by` names and the first `original` | When a user message is rewritten before persistence |
| `plugin_context { id, plugin_id, plugin_name, plugin_version, text, created_at, consumed_by }` | Full text added by `after-assistant`, its source, and the user message id that consumed it | When `after-assistant` returns `add-context`; updated when consumed |

Together these records preserve each request's plugin prompt sections, applied replacement text, plugin tool names and schema digests, skill and team names and manifest digests, rewrites, added context, and drops even after the plugin upgrades, changes KV, or is uninstalled. Plugin skills and teams are recorded in `plugin_contributions` with their names and the SHA-256 of `SKILL.md` or the team manifest, including the shadowed-resource rules resolved by the catalogs; their bodies are not stored in the session, so locate the matching package by `package_digest`. Keep the package or its digest if you need to audit old plugin skill or team content. The model-facing heading, precedence sentence, and plugin context header are host text, not plugin snapshots. For prefix and suffix contributions the snapshot is the plugin's section text verbatim after interpolation; for a replace-all contribution it is the applied replacement text, including any appended `## Tools`, `## Tool Guidelines`, or `## Environment` sections.

## Manifest Reference

`plugin.toml` is TOML encoded as UTF-8. Unknown keys are rejected at every level, including inside permission, contribution, and configuration tables. A TOML type mismatch is rejected. All manifest failures report `plugins.invalid_package` unless the table states otherwise. The manifest is capped at 64 KiB.

### Top-Level Fields

| Field | Type | Required | Constraint | Error |
| --- | --- | --- | --- | --- |
| `schema_version` | integer | yes | Exactly `1` | `plugins.invalid_package` |
| `id` | string | yes | 3–96 ASCII bytes, at least two dot-separated segments. Each segment starts with a lowercase letter, continues with lowercase letters, digits, or `-`, and does not end with `-` | `plugins.invalid_package` |
| `name` | string | yes | 1–128 Unicode characters, no control characters | `plugins.invalid_package` |
| `version` | string | yes | SemVer 2.0.0. An upgrade requires strictly greater precedence | `plugins.invalid_package` or `plugins.not_newer` |
| `world` | string | yes | Exactly `interactive-plugin`, `media-provider-plugin`, or `browser-plugin` | `plugins.invalid_package` |
| `wit_version` | string | yes | SemVer `1.0.0` for every world, `1.3.0` or `1.4.0` for `interactive-plugin` only, or `1.1.0` or `1.2.0` for `media-provider-plugin` only | `plugins.incompatible_version` |
| `permissions` | table | no | See below | `plugins.invalid_package` |
| `contributions` | table | no | See below | `plugins.invalid_package` |
| `config` | table | no | Only the `fields` key is accepted | `plugins.invalid_package` |

Examples of valid ids are `example.settings-page`, `com.acme.media`, and `a.b`. `myplugin` is invalid because it has one segment; `Example.Plugin` is invalid because segments start with lowercase letters; `example.trailing-` is invalid because a segment ends with `-`.

### Permissions

All permissions default to empty or `false`. A plugin runs with the intersection of its manifest declaration and the permissions the user approved at install time.

| Field | Type | Default | What it allows |
| --- | --- | --- | --- |
| `network_origins` | array of strings | empty | `host-http.send` to exactly these origins |
| `node_read` | boolean | `false` | `read-input`, `read-prompt-source` (1.3.0) and `write-prompt` (1.3.0, together with `node_write`) for the node of the running action |
| `node_status` | boolean | `false` | `set-status` and `clear-status` for the node of the running action |
| `node_output` | boolean | `false` | Reserved. No host function writes node output in this release |
| `node_write` | boolean | `false` | `write-prompt` for the node of the running action; `interactive-plugin` 1.3.0 or 1.4.0 only |
| `storage` | boolean | `false` | `host-kv.get`, `set`, `delete` and `list`; `interactive-plugin` 1.3.0 or 1.4.0 only |
| `assistant_prompt` | boolean | `false` | Add prefix and suffix sections to the assistant system prompt; `interactive-plugin` 1.4.0 only |
| `assistant_prompt_replace` | boolean | `false` | Provide a whole-system-prompt replacement, switched on separately by the user; `interactive-plugin` 1.4.0 only |
| `assistant_input` | boolean | `false` | Read and rewrite or reject user messages before they are sent; `interactive-plugin` 1.4.0 only |
| `assistant_observe` | boolean | `false` | Read the assistant's reply and add context to the next turn; `interactive-plugin` 1.4.0 only |
| `assistant_tools` | boolean | `false` | Offer tools to the assistant; `interactive-plugin` 1.4.0 only |
| `assistant_commands` | boolean | `false` | Add slash commands; `interactive-plugin` 1.4.0 only |
| `browser_control_origins` | array of strings | empty | Browser tab control for `browser-plugin` only |
| `browser_external_origins` | array of strings | empty | Opening pages for `browser-plugin` only |
| `browser_signin_origins` | array of strings | empty | Signed-in sessions for `browser-plugin` only |
| `browser_attach` | boolean | `false` | Attaching project files for `browser-plugin` only |
| `browser_capture` | boolean | `false` | Capturing downloads for `browser-plugin` only |
| `loopback` | boolean | `false` | `host-http` requests to a confirmed `http://127.0.0.1:<port>` origin for `media-provider-plugin` 1.2.0 only |

Each origin entry is a complete origin URL, not a pattern. It must use `https`, contain no user name or password, no path other than `/`, no query, no fragment, and no port other than the default. The host must be a DNS name containing a dot; `localhost`, names ending in `.local`, IP addresses, and names with a leading or trailing dot are rejected. Entries are canonicalized to `https://host`. Duplicate entries collapse. Wildcards and subdomain matching do not exist: `https://api.example.com` does not allow `https://cdn.example.com` or `https://api.example.com:8443`.

`loopback` is a capability flag, not an origin list. It is accepted only for `media-provider-plugin` 1.2.0 packages. Approving it allows the provider to connect to one `http://127.0.0.1:<port>` origin that the user confirms per provider in its settings; the origin is never taken from the guest or from `network_origins`. A package that declares `loopback` with any other world or version is rejected with `plugins.incompatible_version`.

`node_write` and `storage` are capability flags accepted for `interactive-plugin` 1.3.0 and 1.4.0 packages. A package that declares either with any other world or version is rejected with `plugins.incompatible_version`. The install confirmation shows **Can modify node prompts (undoable)** for `node_write` and **Store plugin data on this computer (up to 16 MiB)** for `storage`. Host calls without the approved permission return `plugins.permission_denied`.

The browser permissions are declared and displayed but cannot be exercised in this release because `browser-plugin` does not activate.

### Contributions

| Field | Type | Constraint |
| --- | --- | --- |
| `settings_page` | boolean | `interactive-plugin` or `browser-plugin` only; `true` requires a working `render-settings` export |
| `node_actions` | array of tables | `interactive-plugin` or `browser-plugin` only; each table has exactly `id`, `label_key`, and `node_types` |
| `media_providers` | array of tables | `media-provider-plugin` only; at least one entry; each table has exactly `id` |
| `assistant` | table | `interactive-plugin` 1.4.0 only; see [Assistant Manifest](#assistant-manifest) |

`node_actions` rules:

| Key | Constraint |
| --- | --- |
| `id` | 1–96 ASCII bytes of lowercase letters, digits, `.`, `-`, or `_`; the first and last characters must be letters or digits; unique among node actions |
| `label_key` | 1–128 ASCII bytes of letters, digits, `.`, `-`, or `_`; must exist in `i18n/en.json` |
| `node_types` | Non-empty array of `image`, `video`, or `audio`; no duplicates |

`media_providers` rules:

| Key | Constraint |
| --- | --- |
| `id` | Same identifier rule as a node action id; unique among providers |

The contribution table is validated against the world. An `interactive-plugin` or `browser-plugin` that declares `media_providers` is rejected. A `media-provider-plugin` that declares `settings_page = true`, any node action, or zero media providers is rejected.

### Configuration Fields

`[config.fields.<key>]` declares one plain configuration value. The key rule is 1–64 ASCII bytes of letters, digits, `.`, `-`, or `_`. Each field table accepts exactly three keys:

| Key | Type | Required | Constraint |
| --- | --- | --- | --- |
| `type` | string | yes | `string`, `boolean`, or `integer` |
| `default` | matching TOML value | no | For strings, at most 4096 bytes. For integers, a signed 64-bit value |
| `required` | boolean | no | Defaults to `false` |

Configuration is plain data. It is stored per plugin id and package digest and is never returned to the host UI except through the plugin's own UI tree.

## Declarative UI

A settings page is a JSON tree returned by `render-settings` and `on-settings-event`. The host parses and validates the whole tree before rendering it. The root is a single node. Containers nest children; every other node is a leaf.

### Component Reference

| `type` | Required keys | Optional keys | Behavior |
| --- | --- | --- | --- |
| `column` | `id`, `type` | `children`, `spacing`, `alignment` | Vertical container |
| `row` | `id`, `type` | `children`, `spacing`, `alignment` | Horizontal container |
| `heading` | `id`, `type`, one of `labelKey` / `text` | `a11yKey` | Section heading |
| `text` | `id`, `type`, one of `labelKey` / `text` | `a11yKey` | Body text |
| `divider` | `id`, `type` | `labelKey`, `a11yKey` | Horizontal rule |
| `badge` | `id`, `type`, one of `labelKey` / `text` | `tone`, `a11yKey` | Small status label |
| `callout` | `id`, `type`, one of `labelKey` / `text` | `tone`, `a11yKey` | Highlighted message |
| `button` | `id`, `type`, `labelKey`, `a11yKey` | `variant`, `disabled` | Click event, value `null` |
| `switch` | `id`, `type`, `labelKey`, `a11yKey` | `value`, `disabled` | Commit event, boolean value |
| `textInput` | `id`, `type`, `labelKey`, `a11yKey` | `value`, `placeholderKey`, `disabled`, `multiline`, `rows` | Commit event, string value; multiline commits on blur or Cmd/Ctrl+Enter |
| `select` | `id`, `type`, `labelKey`, `a11yKey`, `value`, `options` | `disabled` | Commit event, selected option value |
| `list` | `id`, `type`, `emptyKey` | `children` | Grouped rows; shows `emptyKey` when `children` is empty |
| `progress` | `id`, `type` | `labelKey`, `a11yKey` | Read-only progress |

Field names are camelCase. A field that is not listed for a component in this table is rejected even when it is valid for another component. Every unknown key, unknown component name, and unknown enumeration value fails with `plugins.invalid_ui`.

### Field Values

| Field | Values | Default |
| --- | --- | --- |
| `spacing` | `tight`, `normal`, `loose` | `normal` |
| `alignment` | `start`, `center`, `end` | `start` |
| `tone` | `neutral`, `success`, `warning`, `danger` | `neutral` |
| `variant` | `primary`, `secondary`, `danger` | `secondary` |
| `disabled` | boolean | `false` |
| `switch.value` | boolean | `false` |
| `textInput.value` | string, at most 4096 characters (a stored configuration string is separately capped at 4096 bytes) | empty string |
| `textInput.multiline` | boolean | `false` |
| `textInput.rows` | integer `1..=20`; allowed only when `multiline = true` | `3` when multiline |
| `select.value` | string matching one option value | required |
| `select.options` | non-empty array of at most 100 objects; each has `value` (1–256 characters, unique) and exactly one of `labelKey` / `text` | required |
| `progress.value` | `null` or a finite number in `0.0..=1.0` | `null` |

`labelKey`, `a11yKey`, `placeholderKey`, and dynamic `text` are non-empty strings of at most 4096 characters. `labelKey` and `text` are mutually exclusive; nodes that accept dynamic text (`heading`, `text`, `badge`, `callout`, and `select` options) require exactly one of them. Dynamic `text` renders as plain text only, without HTML or Markdown. `placeholderKey` is displayed as the multiline placeholder; single-line placeholders are not shown in this release. The host resolves each key against the package localization for the interface locale, then the base language, then `en`. An unresolved key is displayed as literal text only when it contains a space or starts with an uppercase letter; any other unresolved `labelKey` or `a11yKey` prevents the settings page from displaying. A literal fallback is not localized, as described in [Localization](#localization). Add every label and accessibility key to `i18n/en.json`. `button`, `switch` and `textInput` labels still accept only `labelKey`. All interactive components (`button`, `switch`, `textInput`, `select`) require `a11yKey`. `column`, `row`, `divider`, `list` and `progress` do not require either key.

### Tree Limits

| Limit | Value |
| --- | --- |
| Raw JSON size | 256 KiB, measured before parsing |
| Nodes per tree | 512 |
| Depth | 16, with the root at depth 1 |
| Node ids | 1–64 characters, unique within the tree |
| Any label, accessibility, placeholder, or text-input value | 4096 characters |
| Primary buttons | At most one per tree |

An empty container is valid. A tree may use any node as its root; a root `column` is the usual choice.

The UI schema counts `labelKey`, `a11yKey`, `placeholderKey`, dynamic `text`, `textInput.value`, and select option labels and values in Unicode characters, with a limit of 4096 characters; select option values are limited to 256 characters. `placeholderKey` renders for multiline text inputs in this release.

Configuration strings have a separate byte limit. Each string field is at most 4096 UTF-8 bytes and the whole configuration object is at most 64 KiB; `set-config` rejects either violation with `plugins.invalid_package`. A `textInput` therefore accepts up to 4096 Unicode characters in the tree, but a string stored in configuration must also fit in 4096 bytes, so a non-ASCII value can reach the configuration cap first. The settingsPage example enforces this with `value.len() > 4096` before it stores the input and reports a `settings.error` callout instead of sending an oversized configuration.

### Events and Revisions

The host owns revisions. The first accepted tree has revision 1 and every accepted `on-settings-event` response increments it by one. The guest receives the revision of the tree the event belongs to; it never chooses a revision and never needs to store one for validation, because the host drops events for older trees before calling the guest.

Only one interaction is in flight. A click on a button, a committed switch value, or a committed text input value produces one event. The tree returned from the handler replaces the previous tree; it must be complete and independently valid. Returning a tree that fails validation surfaces `plugins.invalid_ui` and keeps the last valid tree on screen.

This tree passes the schema checks and contains one primary button, one switch, one text input, and a callout:

```json
{
  "id": "example.root",
  "type": "column",
  "spacing": "normal",
  "alignment": "start",
  "children": [
    {"id": "example.heading", "type": "heading", "labelKey": "example.heading"},
    {"id": "example.callout", "type": "callout", "labelKey": "example.callout", "tone": "neutral"},
    {"id": "example.compact", "type": "switch", "labelKey": "example.compact", "a11yKey": "example.compact.a11y", "value": false},
    {"id": "example.name", "type": "textInput", "labelKey": "example.name", "a11yKey": "example.name.a11y", "value": "Openflow", "placeholderKey": "example.name.placeholder"},
    {"id": "example.save", "type": "button", "labelKey": "example.save", "a11yKey": "example.save.a11y", "variant": "primary"}
  ]
}
```

## Localization

Every package contains `i18n/<locale>.json`, and `i18n/en.json` is mandatory. The locale part is 1–64 ASCII bytes, starts with a letter, and continues with letters, digits, `-`, or `_`; `en`, `zh-CN`, and `pt_BR` are valid names. A locale file is at most 256 KiB.

A locale file is UTF-8 and a flat JSON object mapping string keys to string values. Nested objects, arrays, numbers, booleans, and null values are invalid. Duplicate keys are invalid. Keys are at most 128 characters and values at most 4096 characters, both counted as Unicode scalar values.

Lookups use the interface locale first, then its base language (the part before `-` or `_`), then `en`. There is no interpolation and no plural handling. For UI labels, an unresolved `labelKey`, `a11yKey`, or `placeholderKey` is displayed as literal text only when it contains a space or starts with an uppercase letter; any other unresolved `labelKey` or `a11yKey` prevents the page from displaying. A literal fallback is not localized: it renders exactly as supplied in every locale, so dynamic text in a literal label cannot be translated. Use fixed dictionary keys for text that must be localized.

`en.json` is validated at install time for every node action `label_key`. A missing key rejects the package with `plugins.invalid_package`. A node status `label-key` must also be an exact key in `en.json`; `set-status` has no literal fallback and returns `plugins.permission_denied` when the key is missing. UI labels are not checked at install time because the tree is dynamic, but every `labelKey` and `a11yKey` used by a UI tree must resolve at runtime, either from the dictionary or as a literal that follows the rule above.

## Error Codes

All stable plugin codes start with `plugins.`. They are the only plugin error codes the host or a plugin reports.

| Code | When it happens |
| --- | --- |
| `plugins.invalid_package` | The archive, manifest, configuration JSON, or localization file violates a structural rule. Also returned for a manifest field with the wrong type or an unknown key, and for a config write with an undeclared key or wrong value type |
| `plugins.incompatible_version` | `wit_version` is not `1.0.0`, not `1.3.0` or `1.4.0` on `interactive-plugin`, or not `1.1.0`/`1.2.0` on a media provider, or the component's imports and exports do not match the declared world or version. Unknown imports, missing exports (including missing `guest-assistant` on 1.4.0), missing `host-media`, and mismatched signatures all fail ABI validation with this code. Also returned when `node_write` or `storage` is declared on a world or version other than `interactive-plugin` 1.3.0 or 1.4.0 |
| `plugins.not_newer` | An install would replace an existing plugin id with a version whose precedence is not strictly greater, or with the same version and different package bytes |
| `plugins.permission_denied` | A host call is outside the manifest declaration, the approved grants, or the current call purpose. Also returned for an undeclared provider id, a node action without the approved `node_read` grant, a `write-prompt` without the approved `node_write` grant, a `host-kv` call without the approved `storage` grant, a status label that is not an exact key in `en.json`, a `host-core.set-config` or `host-assistant.set-contributions` call from a hook instance, `host-assistant.set-contributions` outside `on-settings-event` or `run-command`, a `host-node` call outside a node action, `set-contributions` for a declared contribution whose required permission is not granted, and `set-contributions(kinds, true)` with no foreground confirmation surface |
| `plugins.capability_unavailable` | The capability does not exist for this plugin: a settings page that was not declared, provider calls on a non-provider world, a browser world load, multipart HTTP, a bound-auth HTTP request, assistant exports on a non-1.4.0 package, `set-contributions` naming an undeclared contribution, or an absent host facility |
| `plugins.resource_limit` | The guest exceeded 10,000,000 fuel units in one call, grew total linear memory beyond 64 MiB, exceeded the 10,000-element table limit or the 32-call queue, sent an HTTP request body larger than 2 MiB, or supplied a package file larger than 20 MiB. A hook instance that cannot be created because no live store is available marks the plugin's hook status resource-limited instead of returning this error to the guest |
| `plugins.trap` | The guest trapped: a panic, an `unreachable`, an out-of-bounds access, or an integer division by zero. The store is destroyed and the fault counts toward the generation latch; the call is not replayed |
| `plugins.timeout` | A call exceeded its deadline: 10 seconds for general calls, 120 seconds for a node action, 5 seconds for activation, 1–15 seconds (default 5) for `prompt-sections`/`before-turn`/`after-assistant`, 10–120 seconds (default 60) for `invoke-tool`, or 10 seconds for `run-command`. Timeout runs from when the call is enqueued. A timed-out call discards that instance's store and counts as a fault |
| `plugins.cancelled` | The host cancelled the call, for example because the plugin was disabled, uninstalled, replaced, or the node action was cancelled. A cancelled call does not count as a fault |
| `plugins.legacy_unsupported` | Openflow reports it for legacy JavaScript plugin inventory entries, which are listed read-only; it never loads or runs them |
| `plugins.invalid_ui` | A UI tree exceeds a limit, contains an unknown component, key, or enumeration value, has duplicate ids or two primary buttons, has `labelKey` and `text` together or neither where dynamic text is allowed, has invalid `select` options or `rows`, or an event value does not match the node |
| `plugins.stale_handle` | A call targets a generation that is no longer active, a UI event uses an old revision, a node or media lease is no longer valid, an assistant hook instance is missing or faulted, or a node action id is no longer declared. In 1.3.0 and 1.4.0 a missing node lease returns `plugins.lease_expired` instead |
| `plugins.config_conflict` | `set-config` used an `expected-revision` that is not the current configuration revision |
| `plugins.node_conflict` | `write-prompt` used a stale `expected-revision` or the source prompt slice changed. The user's edit is kept |
| `plugins.node_busy` | The node is generating, or another plugin action is already running on the node |
| `plugins.plugin_busy` | The same plugin already runs another node action, or a settings event, assistant tool call, or slash command arrived while the plugin is busy with a node action |
| `plugins.lease_expired` | A 1.3.0 or 1.4.0 node action lease was cancelled, expired or revoked before the call |
| `plugins.invalid_input` | `write-prompt` text exceeds 100,000 characters, or writing it would introduce a new compilation diagnostic or break reference syntax (the file is left unchanged). Also returned for assistant output over its limit: a prompt section name that is empty, longer than 64 characters, or duplicated; a rewrite over 100,000 characters; a reject reason over 500 characters; `add-context` text over 8 KiB; `insert-text` over 100,000 characters; or a toast over 200 characters |
| `plugins.kv_limit_exceeded` | A KV key or value exceeds its limit, or the plugin's total KV data would exceed 16 MiB |
| `plugins.read_only` | A team tool called `write_resource` on a plugin-provided team, or another attempt to modify a read-only plugin resource. The host surfaces this as an invalid-command error carrying `plugins.read_only` |

A guest returns a failure from any export as `failure { code, detail-key }`. `code` may be the full stable string (`plugins.permission_denied`) or only the suffix (`permission_denied`); an unrecognized value becomes `plugins.trap`. `detail-key` is forwarded to the host only when the key exists in `en.json`; otherwise it is dropped. Returning a failure does not fault the plugin, even when the code maps to `plugins.trap`; only an actual Wasm trap counts as a fault.

For 1.1.0 and 1.2.0 media calls, the twelve `providers.*` domain codes listed in [Failure codes and timeouts](#failure-codes-and-timeouts) are preserved instead of being folded into `plugins.trap`. Return `providers.task_failed` for a terminal remote task failure and the remaining domain codes for the corresponding transport, auth or request failures. `plugins.permission_denied`, `plugins.cancelled`, `plugins.timeout` and `plugins.stale_handle` keep their host meaning in every world.

## Packaging

An `.ofplugin` package is a ZIP archive with this layout:

```text
plugin.toml
plugin.wasm
i18n/en.json
i18n/zh-CN.json
assets/example.png
skills/review/SKILL.md
teams/writing-team/team.json
tools/lookup.schema.json
```

`plugin.toml` and `plugin.wasm` are required and live at the archive root, exactly once each. `i18n/<locale>.json` files are optional except `en`. `assets/**` entries are accepted and stored, but no host interface exposes them in this release. `skills/**` and `teams/**` entries require the matching 1.4.0 manifest contribution; `tools/**` entries are validated on any package version and used only by declared 1.4.0 assistant tools, as described in [Assistant Package Layout and Limits](#assistant-package-layout-and-limits). No other path is accepted: `src/`, `Cargo.toml`, `README.md`, `target/`, `dist/`, `.DS_Store`, `__MACOSX/`, and nested package directories are all rejected.

### Package Limits

| Limit | Value |
| --- | --- |
| Archive size | 20 MiB |
| Total uncompressed size | 20 MiB |
| Entries | 1–2000 |
| Path | 1024 bytes, at most 32 segments, each at most 255 bytes |
| Manifest | 64 KiB |
| Locale file | 256 KiB |
| Assistant skills / teams / tools | Skills 4 MiB, 256 files, depth 4; teams 4 MiB, 512 files, depth 8; tool schemas 32 files, 64 KiB each |

Entries must use UTF-8 names without backslashes, colons, or control characters. Absolute paths, empty segments, `.` and `..` segments, segments ending in a dot or space, and reserved Windows device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`, case-insensitive) are rejected. Paths that collide after case folding and Unicode NFC normalization are rejected, as are file and directory prefix conflicts such as `i18n` as a file and `i18n/en.json` as a child.

Compression must be Stored or Deflated. Stored entries must declare equal compressed and uncompressed sizes. Encrypted entries, symlinks, special files, ZIP64 archives, multi-volume archives, data descriptors with inconsistent headers, and CRCs that do not match are rejected. Directory entries are accepted only for `i18n`, `assets`, `skills`, `teams`, `tools`, and below those directories; avoid them entirely.

### Build and Package Commands

These commands use the settings page example; substitute the crate name and archive name for the other examples:

```sh
rustup target add wasm32-unknown-unknown
cargo generate-lockfile
cargo build --locked --release --target wasm32-unknown-unknown
target_dir="${CARGO_TARGET_DIR:-target}"
wasm-tools component new "$target_dir/wasm32-unknown-unknown/release/example_settings_page.wasm" -o plugin.wasm
wasm-tools validate plugin.wasm
rm -rf dist
mkdir dist
cp plugin.toml dist/plugin.toml
cp plugin.wasm dist/plugin.wasm
cp -R i18n dist/
cd dist
rm -f ../example-settings-page.ofplugin
zip -X -D -9 -r ../example-settings-page.ofplugin plugin.toml plugin.wasm i18n
cd ..
unzip -l example-settings-page.ofplugin
```

Cargo writes the component input to `${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/<crate>.wasm`, where `CARGO_TARGET_DIR` defaults to `target/`. Cargo replaces each `-` in the crate name with `_` in the file name: the `example-settings-page` crate produces `example_settings_page.wasm`, and `my-plugin` produces `my_plugin.wasm`.

`cargo generate-lockfile` creates the `Cargo.lock` that `--locked` requires. Run it once before the first `--locked` build when the example has no lock file; `--locked` fails until the file exists. After that, `--locked` builds reproduce the resolved versions. `wasm-tools component new` wraps the core module into a component and embeds the component type generated by `wit-bindgen`; do not strip custom sections before this step. `wasm-tools validate` checks the resulting component.

`zip -X` omits extra file attributes, `-D` omits directory entries, `-9` uses Deflate, and `-r` recurses into `i18n`. The archive is created one directory above `dist`, so the `plugin.toml`, `plugin.wasm`, and `i18n/` entries are at the root of the archive. Info-ZIP may store an entry instead of deflating it when compression is ineffective; both Stored and Deflated entries are accepted. The `rm -f` makes the command repeatable instead of updating an old archive. Never create the archive with a file manager that adds `__MACOSX/` or `.DS_Store`.

A package with `assets/` also copies that directory into `dist` and adds `assets` to the `zip` file list after `i18n`.

On a host without `zip`, run the commands through `cp -R i18n dist/` and create the archive with Python:

```sh
cd dist
rm -f ../example-settings-page.ofplugin
python3 - <<'PY'
import zipfile

entries = ["plugin.toml", "plugin.wasm", "i18n/en.json", "i18n/zh-CN.json"]
with zipfile.ZipFile("../example-settings-page.ofplugin", "w", zipfile.ZIP_DEFLATED) as archive:
    for entry in entries:
        archive.write(entry, entry)
PY
cd ..
python3 -m zipfile -l example-settings-page.ofplugin
```

The Python archive contains only the listed entries, has no directory entries, and uses Deflated entries. Add every locale file and `assets/<file>` entry to the list.

`unzip -l` or `python3 -m zipfile -l` must show only the intended files. `wasm-tools component wit plugin.wasm` prints the component's worlds, imports, and exports for comparison with the WIT contract.

## Installing and Running in Openflow

1. Open the **Plugins** route from the sidebar.
2. Choose **Install plugin…** and select the `.ofplugin` file.
3. Openflow reads the file once, verifies the package, computes its SHA-256 digest, and type-checks the component against the declared world. A package that fails any check shows an error and is not installed.
4. Review the permission dialog. It names the package, the plugin ID, the version, the first 16 characters of the SHA-256 digest with a **Copy SHA-256** action, and every requested permission with its exact origins, or states that the plugin requests no permissions. For a 1.4.0 assistant package it also lists any bundled skills and teams (which need no permission), and when `assistant_input` or `assistant_observe` is combined with `network_origins` it adds the warning that the plugin can read conversation content and the addresses it may contact.
5. Choose **Install**. The plugin is copied into the Openflow data directory, its grants are stored, assistant resources are unpacked read-only, and the plugin is activated. Assistant contribution switches start at their defaults (`replace-all` off, other declared and authorized contributions on); the first assistant plugin receives extension order 0, and later ones are appended.

The plugin card shows the name, id, version, status badge, enable switch, and a **Configure…** action when the package contributes a settings page. Disabling stops the plugin but keeps its approved permissions and configuration; enabling it again does not ask for approval. **Uninstall…** in the card menu stops the plugin and revokes its permissions while keeping the installed package copy, configuration, credentials and plugin KV data; a separate **Delete local data…** confirmation removes the package copy, configuration, credentials and plugin KV data.

Packages are local files and are not signed in this release. The SHA-256 digest in the dialog identifies the exact bytes that were verified and installed.

### Where the Contributions Appear

Settings pages open from **Configure…** on the plugin card, under **Settings > Plugins**. The page is rendered entirely from the plugin's declarative tree; it contains host-rendered headings, text, callouts, badges, buttons, switches, text inputs (including multiline), selects, lists, and progress bars. While the plugin runs a node action, its page shows the busy copy and reloads when the action finishes.

Node actions appear in the semantic node context menu under **Plugin actions** when exactly one node is selected, the plugin has the approved `node_read` permission, and the action lists that node's media type. Entries are greyed out while the node is generating, the node already runs a plugin action, or that plugin already runs an action on another node. If the action can contact network origins, Openflow first shows a confirmation that names the destinations; an action without destinations runs directly. While the action runs, the node card shows a read-only status row with the plugin label and, when the status is cancellable, a cancel button.

Media provider packages appear in the installed list and pass the same verification, but they contribute no settings page and no node actions. Their provider functions are reached through the host provider API; product screens do not call them in this release.

Assistant packages show an **Assistant extensions** section on the plugin's host settings page. It lists each declared contribution with its own switch (**Skills**, **Teams**, **System prompt sections**, **Replace whole system prompt**, **Tools**, **Slash commands**, **Before-send hook**, and **After-reply hook**), marks replace-all conflicts when an earlier enabled plugin already has replace-all on, shows the hook instance status (**Running**, **Not enabled**, **Stopped after errors**, or **Not enabled: insufficient resources**), and offers **Re-enable assistant extensions** only while the status is **Stopped after errors**. The **Assistant extension order** section on the **Settings > Plugins** installed list orders plugins with move-up and move-down controls for skill/team same-name precedence and for section, replace-all, before-turn, and after-assistant execution. Turning a contribution off takes effect immediately: section/replace hooks stop contributing, tools and slash commands disappear, skills and teams vanish from lists, and the replace-all switch is the same state shown by the session banner and reported by `contribution-states()`. When a plugin requests enabling contributions from its own settings page or a slash command, the host shows one confirmation per call; rejecting leaves the switches off. Skills and teams carry the plugin as their source and are read-only; plugin skills appear in the Skills tab and `Read skill` shows their `plugin://` location, and plugin teams reject `write_resource` with `plugins.read_only`. Disabling a plugin keeps its assistant switches and order; upgrading re-prompts for permissions, preserves switches for still-declared contributions and the stored extension order, gives newly declared contributions their defaults, and drops removed ones. Uninstalling removes the assistant record and unpacked directory; reinstalling starts from defaults, while retained configuration and KV remain until **Delete local data…**. The plugin's configuration survives upgrades, so a mode stored in configuration is retained.

## Iterating and Upgrading

Rebuild, repackage, and install again. A package with the same plugin id replaces the installed one only when its SemVer precedence is strictly greater. Build metadata does not count: `1.0.0+build2` is not newer than `1.0.0+build1`, and `1.0.0-rc.1` is older than `1.0.0`. The same version with identical bytes is accepted as a reinstall; the same version with different bytes returns `plugins.not_newer`.

An upgrade requires permission approval again, even when the permission list is unchanged. Configuration for fields that still exist is carried over; fields removed from the new manifest are dropped and new fields take their defaults. Assistant contribution switches for contributions declared in both versions and the plugin's extension order are preserved; newly declared contributions take their defaults (`replace-all` off, others on when authorized), and removed contributions are dropped. Unpacked resources move to the new package-digest directory and old digest directories are removed after the new version activates. If the new version fails validation or activation, the previous version, grants, and configuration are restored. Installing an assistant plugin also rejects a tool-name prefix or `short_name` collision with another installed assistant plugin (`plugins.invalid_package`) before installation; an upgrade does not collide with its own previous record.

During development, either bump the patch version for each package or uninstall and reinstall. Uninstalling keeps configuration but removes the registration, so reinstalling starts the plugin from its manifest defaults rather than the retained values; permissions are always approved again.

## Common Rejections

| Code | Cause | Fix |
| --- | --- | --- |
| `plugins.invalid_package` | `plugin.wasm` is a core Wasm module, not a component | Run `wasm-tools component new` on the `cargo build` output |
| `plugins.invalid_package` | `plugin.wasm` is missing, duplicated, or not at the archive root | Include exactly one root `plugin.wasm` from `wasm-tools component new` |
| `plugins.incompatible_version` | An export is missing, a signature differs, or the component imports an unknown interface such as WASI | Implement every interface of the world; check `wasm-tools component wit` against the WIT contract |
| `plugins.invalid_package` | The archive contains `my-plugin/plugin.toml` instead of a root `plugin.toml` | Zip from inside the staging directory and name only `plugin.toml`, `plugin.wasm`, and `i18n` |
| `plugins.invalid_package` | Extra root entries such as `Cargo.toml`, `README.md`, `src/`, or `.DS_Store` | Include only the allowed path kinds: `plugin.toml`, `plugin.wasm`, `i18n/`, `assets/`, and for 1.4.0 `skills/`, `teams/`, `tools/` |
| `plugins.invalid_package` | Directory entries other than `i18n`, `assets`, `skills`, `teams`, `tools`, and below those directories | Use `zip -D` |
| `plugins.invalid_package` | `i18n/en.json` is missing | Add it; `en` is mandatory |
| `plugins.invalid_package` | A node action `label_key` is missing from `en.json` | Add the exact key to `i18n/en.json` |
| `plugins.invalid_package` | A manifest key is misspelled or unknown, for example `wit-version` or `nodeActions` | Use the exact snake_case keys in this guide |
| `plugins.invalid_package` | `world` is `interactive` instead of `interactive-plugin` | Use one of the three exact world names |
| `plugins.incompatible_version` | `wit_version` is not `1.0.0`, not `1.3.0`/`1.4.0` on an interactive plugin, or not `1.1.0`/`1.2.0` on a media provider; a 1.4.0 component omits `guest-assistant` | Set `wit_version` to the contract the component was built against and implement every export of that world |
| `plugins.incompatible_version` | `node_write` or `storage` is declared on a non-1.3.0/1.4.0 or non-interactive manifest | Use `interactive-plugin` 1.3.0 or 1.4.0 or remove the permission |
| `plugins.invalid_package` | Assistant permissions or `[contributions.assistant]` are declared on a non-1.4.0 or non-interactive manifest | Use `interactive-plugin` 1.4.0 or move the package to 1.3.0 without assistant declarations |
| `plugins.invalid_package` | A declared assistant contribution lacks its permission, `sections.replace_all = true` lacks `assistant_prompt_replace`, `before_turn` lacks `assistant_input`, `after_assistant` lacks `assistant_observe`, `tools` lacks `assistant_tools`, or `commands` lacks `assistant_commands` | Declare the matching permission in `[permissions]` |
| `plugins.invalid_package` | Commands are declared without `short_name`, a tool/short_name collides with another installed assistant plugin, a tool schema path is not under `tools/` or is missing, or a tool `description_key`/command key is missing from `en.json` | Add `short_name`, choose a unique short name or plugin id (the tool prefix is derived from the id), add the schema file, and add the keys |
| `plugins.invalid_package` | `skills = true` with no files under `skills/`, `teams = true` with no files under `teams/`, or a `skills/`/`teams/` directory present without the matching flag | Ship at least one file per declared directory and declare the matching flag |
| `plugins.invalid_package` | A tool schema file is larger than 64 KiB, not UTF-8 JSON object, or the package has more than 32 files under `tools/` | Move parameters into the JSON Schema within 64 KiB and keep at most 32 schema files |
| `plugins.read_only` | A team tool tried to write a resource of a plugin-provided team | Plugin teams are read-only; edit the package and upgrade it instead |
| `plugins.plugin_busy` on a tool or slash command | A node action from the same plugin is still running | Wait for the node action to finish; tools return a busy tool error and commands report busy |
| `plugins.invalid_input` from an assistant export | `prompt-sections` returned an empty, duplicate, or over-64-character name; a rewrite exceeded 100,000 characters; a reject reason exceeded 500 characters; `add-context` exceeded 8 KiB; `insert-text` exceeded 100,000 characters; or a toast exceeded 200 characters | Return values within the documented limits and return a `failure` instead of invalid data |
| `plugins.permission_denied` from `host-assistant.set-contributions` | Called from the hook instance, a tool or node-action call, a scheduled run, without a foreground confirmation listener, or for an undeclared permission | Call it only from `on-settings-event` or `run-command` on the main instance with declared, authorized contributions |
| A hook never sees `activate()` state | `prompt-sections`, `before-turn`, or `after-assistant` depends on a static or memory initialized by `activate()` | Store hook state in `host-kv` or configuration and read it per call; re-read configuration in the hook |
| `plugins.node_busy` / `plugins.plugin_busy` | A second node action runs on the same node or the same plugin already runs an action | Wait for the running action to finish; the menu greys out busy entries |
| `plugins.lease_expired` | A 1.3.0 node action kept using its lease after cancellation, expiry or revocation | Stop calling node host functions after cancellation and return promptly |
| `plugins.node_conflict` / `plugins.invalid_input` | `write-prompt` used a stale revision or wrote text that is too long, breaks references or introduces a compile error | Re-read `read-prompt-source`, preserve `@{...}` references, and retry with the new revision |
| `plugins.kv_limit_exceeded` | A KV key/value exceeds its limit or the plugin's total exceeds 16 MiB | Delete unused keys or keep values smaller |
| `plugins.invalid_package` | A `media-provider-plugin` declares a settings page, node actions, or no media providers | Remove settings and actions; declare at least one `[[contributions.media_providers]]` |
| `plugins.invalid_package` | An `interactive-plugin` or `browser-plugin` declares media providers | Move the provider to a `media-provider-plugin` package |
| `plugins.invalid_package` | The plugin id has one segment, uppercase letters, or a trailing hyphen | Use at least two lowercase dotted segments such as `com.example.my-plugin` |
| `plugins.invalid_package` | The version is `1.0` or `v1.0.0` | Use three numeric components such as `1.0.0` |
| `plugins.not_newer` | Reinstalling changed bytes with an unchanged version | Increase the patch version |
| `plugins.invalid_package` | A network origin uses `http`, has a path, or is `localhost` | Use a public `https://host` origin with no path or port |
| `plugins.invalid_package` | A locale file contains nested objects, numbers, or duplicate keys | Use a flat object of unique string keys and string values |
| `plugins.invalid_package` | A config string default exceeds 4096 bytes | Shorten it |
| `plugins.invalid_package` | The archive or its unpacked content exceeds 20 MiB | Build release, remove build artifacts and unused assets, and keep only the packaged files |
| `plugins.resource_limit` | The selected package file exceeds 20 MiB before inspection | Reduce the package size; the source file is checked before the archive is parsed |
| `plugins.invalid_package` | A required config field has no default, so installation cannot build the initial configuration | Add a default or make the field optional |
| `plugins.invalid_ui` | A text-bearing node has no `labelKey`, or an interactive node has no `a11yKey` | Add both keys |
| `plugins.invalid_ui` | A tree has two `primary` buttons | Keep one primary button and use `secondary` for the rest |
| `plugins.invalid_ui` | Two nodes share an id | Make ids unique within the tree |
| `plugins.invalid_ui` | A component uses `text-input`, `text_input`, or an unsupported key such as `tooltip` | Use the exact camelCase type and only the fields listed for it |
| `plugins.invalid_ui` | `progress.value` is outside `0.0..=1.0` | Use `null` or a value in range |
| `plugins.permission_denied` | `set-status` uses a label key that is not an exact key in `en.json`, including a literal status string | Add the exact key to `i18n/en.json`; status labels are not literals |
| `plugins.permission_denied` | `read-input` or status calls run without `node_read` or `node_status` | Declare the permission, reinstall, and re-approve |
| `plugins.permission_denied` | A node host call runs from `on-host-event` or `render-settings`, or `set-config` runs from `activate` | Keep node calls in `invoke`; write configuration outside `activate` |
| `plugins.config_conflict` | `set-config` sends an old revision | Always pass the revision from the latest `get-config` or `set-config` response |
| `plugins.trap` | The guest panicked, unwrapped an error, or indexed out of bounds | Return failures instead; rebuild with checked code |
| `plugins.resource_limit` | One call used more than 10,000,000 fuel or the plugin grew past 64 MiB | Shorten the work and allocate less |
| `plugins.timeout` | A call ran longer than 10 seconds or activation longer than 5 seconds | Split work into calls and remove blocking loops |
| `plugins.capability_unavailable` | `render-settings` ran without `settings_page = true`, or provider calls ran on a non-provider world | Declare the contribution or stop calling the export |
| `providers.invalid_config` after configuring a loopback provider | The saved address is not `http://127.0.0.1:<port>`, the `loopback` permission was not approved, or the confirmed origin differs from `baseUrl` | Use an explicit 127.0.0.1 address and port, reinstall to approve `loopback`, and confirm the origin again after changing the address |
| `providers.audio_conversion_unavailable` | `convert-audio` ran without a usable FFmpeg, the installed FFmpeg lacks `libmp3lame`, or the conversion failed | Install FFmpeg with `libmp3lame`, set its path in settings, and fall back to WAV when conversion is unavailable |

## Resource Budgets

| Budget | Value |
| --- | --- |
| General call timeout | 10 seconds |
| Node action timeout | 120 seconds |
| Provider `bind` / `generate` / `resume` / `cancel` / `price` / `balance` | 15 / 60 / 60 / 30 / 8 / 20 seconds; a 1.2.0 catalog may raise `generate` to 20 minutes, the task budget to 2 hours, and a `resume` call that stages a download to its `downloadMs` (at most 5 minutes) |
| Assistant hooks (`prompt-sections`, `before-turn`, `after-assistant`) | 5 seconds default, 1–15 seconds declared; `before-turn` also has a combined 20-second budget across all plugins |
| Assistant tool call (`invoke-tool`) | 60 seconds default, 10–120 seconds declared |
| Assistant slash command (`run-command`) | 10 seconds fixed |
| Assistant system prompt | 50,000 characters total; plugin prefix + suffix 32,000 characters per plugin; replace-all 40,000 characters; 1,000-character host reserve |
| Assistant section name | 1–64 Unicode characters, unique within one response |
| Assistant rewrite / reject / context / command text | Rewrite 100,000 characters; reject reason 500 characters; added context 8 KiB; command args 4,096 characters (longer arguments are rejected before the plugin runs, with the composer text unchanged); `insert-text` 100,000 characters; toast 200 characters |
| Assistant tool output | 64 KiB UTF-8 bytes, truncated with the marker `已截断` |
| Activation timeout | 5 seconds |
| Deactivation timeout | 500 milliseconds |
| Fuel per call (interactive and browser) | 10,000,000 units |
| Fuel per call (media provider) | 1,000,000,000 units |
| Total linear memory per store (interactive and browser) | 64 MiB |
| Total linear memory per store (media provider) | 512 MiB |
| Wasm stack | 1 MiB |
| Queued calls per generation | 32 |
| In-flight calls per plugin instance | 8 normal calls plus 2 long media generate calls |
| Live plugin stores | 16, shared by main and hook instances; a hook that cannot get a store is resource-limited |
| Faults before the instance latches | 3 within 10 minutes, counted separately per main and hook instance |
| HTTP request and response | 2 MiB each outside provider calls; 128 MiB request and 64 MiB response during media provider calls, 128 MiB response for `send-staged` |
| Reference lease | 100 MiB per lease, 512 MiB per plugin generation, 30 minute lifetime |
| Host media read | 4 MiB per call |
| Staged file | 100 MiB per file, 8 files and 256 MiB per call |
| UI JSON, nodes, depth | 256 KiB, 512 nodes, 16 levels; `select` options up to 100; multiline `rows` 1–20 |
| Configuration object and each string field | 64 KiB and 4096 UTF-8 bytes; a `textInput` may hold up to 4096 characters before the stricter configuration cap applies |
| Plugin KV | Key 1–256 characters, value 256 KiB, total 16 MiB per plugin, `list` returns at most 1,000 keys |
| Node actions | One running action per node across plugins and one per plugin; 120 seconds timeout; cancellation within 1 second |
| Assistant package resources | Skills 4 MiB / 256 files / depth 4; teams 4 MiB / 512 files / depth 8; 32 tool schema files of 64 KiB each |

Any call that traps, times out, or is cancelled destroys that instance's store. While the instance remains usable, the next call creates a fresh store; for the main instance it runs `activate` again, while a hook instance never runs `activate`. Cancellation does not count as a fault. An instance faults permanently after three counted faults within ten minutes; a hook fault disables only the hook capabilities and leaves the main instance usable, while a main fault faults the whole plugin and releases the hook instance. Disabling and enabling the plugin, or upgrading it, starts new generations with fresh fault counts; **Re-enable assistant extensions** resets a faulted hook. Calls are never replayed automatically.

## Example: Settings Page

`examples/plugins/settingsPage` is an `interactive-plugin` with a settings page. It reads and writes three configuration fields through `get-config` and `set-config` and renders a column with a heading, text, a callout, a divider, a switch, a text input, a badge, and a primary button. Switch and text input commits update local state; the Save button writes the complete configuration object. A configuration conflict reloads the stored configuration and reports it in a callout.

`wit/plugin.wit` is byte-for-byte the listing in [The WIT Contract](#the-wit-contract).

| File | Purpose |
| --- | --- |
| `Cargo.toml` | Package metadata and dependencies |
| `plugin.toml` | Manifest with `settings_page = true` and three config fields |
| `src/lib.rs` | Plugin implementation |
| `i18n/en.json` | English labels |
| `i18n/zh-CN.json` | Simplified Chinese labels |
| `README.md` | Build, package, and install steps for this example |

### `Cargo.toml`

```toml
[package]
name = "example-settings-page"
version = "1.0.0"
edition = "2024"
publish = false

[lib]
crate-type = ["cdylib"]

[dependencies]
serde = { version = "1", features = ["derive"] }
serde_json = "1"
wit-bindgen = "=0.60.0"

[workspace]
```

### `plugin.toml`

```toml
schema_version = 1
id = "example.settings-page"
name = "Example Settings Page"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"

[permissions]

[contributions]
settings_page = true

[config.fields.compact]
type = "boolean"
default = false

[config.fields.display_name]
type = "string"
default = "Openflow"

[config.fields.refresh_minutes]
type = "integer"
default = 5
```

### `i18n/en.json`

```json
{
  "settings.title": "Example settings",
  "settings.description": "This page is rendered from the plugin's declarative UI tree.",
  "settings.callout": "Changes stay on this page until you choose Save.",
  "settings.compact": "Compact mode",
  "settings.compact.a11y": "Enable compact mode",
  "settings.display_name": "Display name",
  "settings.display_name.a11y": "Display name",
  "settings.display_name.placeholder": "Enter a display name",
  "settings.refresh": "Refresh interval",
  "settings.save": "Save",
  "settings.save.a11y": "Save plugin settings",
  "settings.saved": "Settings saved.",
  "settings.reloaded": "Settings changed elsewhere and were reloaded.",
  "settings.error": "The settings could not be saved."
}
```

### `i18n/zh-CN.json`

```json
{
  "settings.title": "示例设置",
  "settings.description": "此页面由插件的声明式 UI 树渲染。",
  "settings.callout": "在你选择“保存”之前，更改只保留在此页面。",
  "settings.compact": "紧凑模式",
  "settings.compact.a11y": "启用紧凑模式",
  "settings.display_name": "显示名称",
  "settings.display_name.a11y": "显示名称",
  "settings.display_name.placeholder": "输入显示名称",
  "settings.refresh": "刷新间隔",
  "settings.save": "保存",
  "settings.save.a11y": "保存插件设置",
  "settings.saved": "设置已保存。",
  "settings.reloaded": "设置已在别处更改并已重新加载。",
  "settings.error": "无法保存设置。"
}
```

### `src/lib.rs`

```rust
wit_bindgen::generate!({
    path: "wit",
    world: "interactive-plugin",
});

use std::sync::{Mutex, MutexGuard, OnceLock};

use exports::openflow::plugin::guest_lifecycle::Guest as LifecycleGuest;
use exports::openflow::plugin::guest_node_actions::Guest as NodeActionsGuest;
use exports::openflow::plugin::guest_ui::Guest as UiGuest;
use openflow::plugin::host_core::{get_config, set_config};
use openflow::plugin::types::{ActionInput, Failure, HostEvent};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
struct Config {
    compact: bool,
    display_name: String,
    refresh_minutes: i64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            compact: false,
            display_name: "Openflow".to_owned(),
            refresh_minutes: 5,
        }
    }
}

struct State {
    config: Config,
    revision: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            config: Config::default(),
            revision: String::new(),
        }
    }
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::default()))
}

fn lock_state() -> MutexGuard<'static, State> {
    match state().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn failure(code: &str) -> Failure {
    Failure {
        code: code.to_owned(),
        detail_key: None,
    }
}

fn parse_config(json: &str) -> Config {
    match serde_json::from_str(json) {
        Ok(config) => config,
        Err(_) => Config::default(),
    }
}

fn config_json(config: &Config) -> String {
    json!({
        "compact": config.compact,
        "display_name": config.display_name.clone(),
        "refresh_minutes": config.refresh_minutes,
    })
    .to_string()
}

fn render(config: &Config, notice: Option<&str>, notice_tone: &str) -> String {
    let mut children = vec![
        json!({"id": "settings.title", "type": "heading", "labelKey": "settings.title"}),
        json!({"id": "settings.description", "type": "text", "labelKey": "settings.description"}),
        json!({"id": "settings.callout", "type": "callout", "labelKey": "settings.callout", "tone": "neutral"}),
        json!({"id": "settings.divider", "type": "divider"}),
        json!({
            "id": "settings.compact",
            "type": "switch",
            "labelKey": "settings.compact",
            "a11yKey": "settings.compact.a11y",
            "value": config.compact,
        }),
        json!({
            "id": "settings.display_name",
            "type": "textInput",
            "labelKey": "settings.display_name",
            "a11yKey": "settings.display_name.a11y",
            "value": config.display_name.clone(),
            "placeholderKey": "settings.display_name.placeholder",
        }),
        json!({
            "id": "settings.refresh.row",
            "type": "row",
            "spacing": "tight",
            "alignment": "center",
            "children": [
                {"id": "settings.refresh.label", "type": "text", "labelKey": "settings.refresh"},
                {"id": "settings.refresh.badge", "type": "badge", "labelKey": format!("{} min", config.refresh_minutes), "tone": "neutral"},
            ],
        }),
        json!({
            "id": "settings.save.row",
            "type": "row",
            "spacing": "tight",
            "alignment": "center",
            "children": [
                {
                    "id": "settings.save",
                    "type": "button",
                    "labelKey": "settings.save",
                    "a11yKey": "settings.save.a11y",
                    "variant": "primary",
                },
            ],
        }),
    ];
    if let Some(notice) = notice {
        children.push(json!({
            "id": "settings.notice",
            "type": "callout",
            "labelKey": notice,
            "tone": notice_tone,
        }));
    }
    json!({
        "id": "settings.root",
        "type": "column",
        "spacing": "normal",
        "alignment": "start",
        "children": children,
    })
    .to_string()
}

fn render_current(notice: Option<&str>, notice_tone: &str) -> String {
    let state = lock_state();
    render(&state.config, notice, notice_tone)
}

fn reload() -> String {
    match get_config() {
        Ok(config) => {
            let parsed = parse_config(&config.json);
            let mut state = lock_state();
            state.config = parsed;
            state.revision = config.revision;
            drop(state);
            render_current(Some("settings.reloaded"), "warning")
        }
        Err(_) => render_current(Some("settings.error"), "danger"),
    }
}

fn save() -> String {
    let (revision, json) = {
        let state = lock_state();
        (state.revision.clone(), config_json(&state.config))
    };
    match set_config(&revision, &json) {
        Ok(config) => {
            let parsed = parse_config(&config.json);
            let mut state = lock_state();
            state.config = parsed;
            state.revision = config.revision;
            drop(state);
            render_current(Some("settings.saved"), "success")
        }
        Err(error)
            if error.code == "plugins.config_conflict" || error.code == "config_conflict" =>
        {
            reload()
        }
        Err(_) => render_current(Some("settings.error"), "danger"),
    }
}

fn event_text(event: &Value) -> Option<String> {
    event
        .get("value")
        .and_then(|value| value.as_str())
        .map(ToOwned::to_owned)
}

fn apply_switch(event: &Value) -> Result<String, Failure> {
    let Some(value) = event.get("value").and_then(|value| value.as_bool()) else {
        return Err(failure("plugins.invalid_ui"));
    };
    {
        let mut state = lock_state();
        state.config.compact = value;
    }
    Ok(render_current(None, "neutral"))
}

fn apply_display_name(event: &Value) -> Result<String, Failure> {
    let Some(value) = event_text(event) else {
        return Err(failure("plugins.invalid_ui"));
    };
    if value.len() > 4096 {
        return Ok(render_current(Some("settings.error"), "danger"));
    }
    {
        let mut state = lock_state();
        state.config.display_name = value;
    }
    Ok(render_current(None, "neutral"))
}

struct Plugin;

impl LifecycleGuest for Plugin {
    fn activate() -> Result<(), Failure> {
        Ok(())
    }

    fn deactivate() {}

    fn on_host_event(_event: HostEvent) -> Result<(), Failure> {
        Ok(())
    }
}

impl UiGuest for Plugin {
    fn render_settings() -> Result<String, Failure> {
        let config = get_config()?;
        let parsed = parse_config(&config.json);
        {
            let mut state = lock_state();
            state.config = parsed;
            state.revision = config.revision;
        }
        Ok(render_current(None, "neutral"))
    }

    fn on_settings_event(event_json: String) -> Result<String, Failure> {
        let event: Value = match serde_json::from_str(&event_json) {
            Ok(event) => event,
            Err(_) => return Err(failure("plugins.invalid_ui")),
        };
        let Some(id) = event.get("id").and_then(|value| value.as_str()) else {
            return Err(failure("plugins.invalid_ui"));
        };
        let Some(kind) = event.get("kind").and_then(|value| value.as_str()) else {
            return Err(failure("plugins.invalid_ui"));
        };
        match (id, kind) {
            ("settings.compact", "commit") => apply_switch(&event),
            ("settings.display_name", "commit") => apply_display_name(&event),
            ("settings.save", "click") => Ok(save()),
            _ => Err(failure("plugins.invalid_ui")),
        }
    }
}

impl NodeActionsGuest for Plugin {
    fn invoke(_action_id: String, _input: ActionInput) -> Result<(), Failure> {
        Err(failure("plugins.capability_unavailable"))
    }
}

export!(Plugin);
```

### `README.md`

````markdown
# settingsPage example

An `interactive-plugin` that contributes a settings page. The page reads and writes three configuration fields with `get-config` and `set-config`, and it uses columns, rows, headings, text, a divider, a callout, a switch, a text input, a badge, and a primary button.

## Files

| File | Contents |
| --- | --- |
| `Cargo.toml` | `cdylib` crate with `wit-bindgen` 0.60.0 |
| `src/lib.rs` | Plugin implementation |
| `wit/plugin.wit` | Host WIT 1.0.0, copied verbatim |
| `plugin.toml` | Manifest |
| `i18n/en.json` | English labels, required |
| `i18n/zh-CN.json` | Simplified Chinese labels |

## Build and package

Prerequisites: Rust 1.85 or newer with the `wasm32-unknown-unknown` target, `wasm-tools` from the 1.254 release line, and Info-ZIP `zip` or Python 3 with the standard `zipfile` module.

`cargo generate-lockfile` creates the `Cargo.lock` that `--locked` requires. Run it once before the first `--locked` build when the example has no lock file; `--locked` fails until the file exists.

```sh
rustup target add wasm32-unknown-unknown
cargo generate-lockfile
cargo build --locked --release --target wasm32-unknown-unknown
target_dir="${CARGO_TARGET_DIR:-target}"
wasm-tools component new "$target_dir/wasm32-unknown-unknown/release/example_settings_page.wasm" -o plugin.wasm
wasm-tools validate plugin.wasm
rm -rf dist
mkdir dist
cp plugin.toml dist/plugin.toml
cp plugin.wasm dist/plugin.wasm
cp -R i18n dist/
cd dist
rm -f ../example-settings-page.ofplugin
zip -X -D -9 -r ../example-settings-page.ofplugin plugin.toml plugin.wasm i18n
cd ..
unzip -l example-settings-page.ofplugin
```

Cargo writes the component input to `${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/<crate>.wasm`, where `CARGO_TARGET_DIR` defaults to `target/`. Cargo replaces each `-` in the crate name with `_`: this crate is `example-settings-page`, so the file is `example_settings_page.wasm`.

The package is `example-settings-page.ofplugin` in this directory. It contains exactly `plugin.toml`, `plugin.wasm`, `i18n/en.json`, and `i18n/zh-CN.json`.

On a host without `zip`, run the commands above through `cp -R i18n dist/`, then create the archive with Python:

```sh
cd dist
rm -f ../example-settings-page.ofplugin
python3 - <<'PY'
import zipfile

entries = ["plugin.toml", "plugin.wasm", "i18n/en.json", "i18n/zh-CN.json"]
with zipfile.ZipFile("../example-settings-page.ofplugin", "w", zipfile.ZIP_DEFLATED) as archive:
    for entry in entries:
        archive.write(entry, entry)
PY
cd ..
python3 -m zipfile -l example-settings-page.ofplugin
```

The Python archive contains only the listed entries, has no directory entries, and uses Deflated entries.

## Install and run

1. Open **Plugins**.
2. Choose **Install plugin…** and select `example-settings-page.ofplugin`.
3. Review the permission dialog and choose **Install**.
4. On the plugin card, choose **Configure…**.

The settings page opens under **Settings > Plugins**. Toggle **Compact mode**, edit **Display name**, then choose **Save**. The save writes the complete configuration object with `set-config`; reopening the page reads the stored values with `get-config`.
````

## Example: Node Action

`examples/plugins/nodeAction` is an `interactive-plugin` with one image node action. It reads the selected node through `read-input`, sets a cancellable status before doing its work, clears the status on completion, and treats `plugins.cancelled` and `plugins.stale_handle` from host calls as a normal cancellation outcome. The world still requires a settings page export and a node action export; the settings export returns `plugins.capability_unavailable` because the manifest does not declare a settings page. The example does not persist output because WIT 1.0.0 has no host call that writes node output.

`wit/plugin.wit` is byte-for-byte the listing in [The WIT Contract](#the-wit-contract).

| File | Purpose |
| --- | --- |
| `Cargo.toml` | Package metadata and dependencies |
| `plugin.toml` | Manifest with `node_read`, `node_status`, and one image node action |
| `src/lib.rs` | Plugin implementation |
| `i18n/en.json` | English labels, including the action label and status label |
| `i18n/zh-CN.json` | Simplified Chinese labels |
| `README.md` | Build, package, and install steps for this example |

### `Cargo.toml`

```toml
[package]
name = "example-node-action"
version = "1.0.0"
edition = "2024"
publish = false

[lib]
crate-type = ["cdylib"]

[dependencies]
wit-bindgen = "=0.60.0"

[workspace]
```

### `plugin.toml`

```toml
schema_version = 1
id = "example.node-action"
name = "Example Node Action"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"

[permissions]
node_read = true
node_status = true

[contributions]

[[contributions.node_actions]]
id = "tag-image"
label_key = "actions.tag-image"
node_types = ["image"]
```

### `i18n/en.json`

```json
{
  "actions.tag-image": "Tag image",
  "actions.working": "Tagging image..."
}
```

### `i18n/zh-CN.json`

```json
{
  "actions.tag-image": "为图像添加标签",
  "actions.working": "正在为图像添加标签..."
}
```

### `src/lib.rs`

```rust
wit_bindgen::generate!({
    path: "wit",
    world: "interactive-plugin",
});

use exports::openflow::plugin::guest_lifecycle::Guest as LifecycleGuest;
use exports::openflow::plugin::guest_node_actions::Guest as NodeActionsGuest;
use exports::openflow::plugin::guest_ui::Guest as UiGuest;
use openflow::plugin::host_node::{clear_status, read_input, set_status};
use openflow::plugin::types::{ActionInput, Failure, HostEvent};

const ACTION_ID: &str = "tag-image";
const STATUS_WORKING: &str = "actions.working";

fn failure(code: &str) -> Failure {
    Failure {
        code: code.to_owned(),
        detail_key: None,
    }
}

fn is_cancellation(error: &Failure) -> bool {
    matches!(
        error.code.as_str(),
        "plugins.cancelled" | "cancelled" | "plugins.stale_handle" | "stale_handle"
    )
}

struct Plugin;

impl LifecycleGuest for Plugin {
    fn activate() -> Result<(), Failure> {
        Ok(())
    }

    fn deactivate() {}

    fn on_host_event(_event: HostEvent) -> Result<(), Failure> {
        Ok(())
    }
}

impl UiGuest for Plugin {
    fn render_settings() -> Result<String, Failure> {
        Err(failure("plugins.capability_unavailable"))
    }

    fn on_settings_event(_event_json: String) -> Result<String, Failure> {
        Err(failure("plugins.capability_unavailable"))
    }
}

impl NodeActionsGuest for Plugin {
    fn invoke(action_id: String, input: ActionInput) -> Result<(), Failure> {
        if action_id != ACTION_ID {
            return Err(failure("plugins.permission_denied"));
        }
        let node = input.node;
        let node_input = match read_input(&node) {
            Ok(value) => value,
            Err(error) if is_cancellation(&error) => return Ok(()),
            Err(error) => return Err(error),
        };
        if node_input.prompt.trim().is_empty() && node_input.references.is_empty() {
            return Ok(());
        }
        match set_status(&node, STATUS_WORKING, true) {
            Ok(()) => {}
            Err(error) if is_cancellation(&error) => return Ok(()),
            Err(error) => return Err(error),
        }
        match clear_status(&node) {
            Ok(()) => Ok(()),
            Err(error) if is_cancellation(&error) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

export!(Plugin);
```

### `README.md`

````markdown
# nodeAction example

An `interactive-plugin` that contributes the image node action `tag-image`. The action reads the node prompt and references, shows a cancellable status while it runs, clears the status when it finishes, and treats cancellation errors from host calls as a normal outcome.

## Files

| File | Contents |
| --- | --- |
| `Cargo.toml` | `cdylib` crate with `wit-bindgen` 0.60.0 |
| `src/lib.rs` | Plugin implementation |
| `wit/plugin.wit` | Host WIT 1.0.0, copied verbatim |
| `plugin.toml` | Manifest with `node_read` and `node_status` permissions and one image node action |
| `i18n/en.json` | English labels, required |
| `i18n/zh-CN.json` | Simplified Chinese labels |

## Build and package

Prerequisites: Rust 1.85 or newer with the `wasm32-unknown-unknown` target, `wasm-tools` from the 1.254 release line, and Info-ZIP `zip` or Python 3 with the standard `zipfile` module.

`cargo generate-lockfile` creates the `Cargo.lock` that `--locked` requires. Run it once before the first `--locked` build when the example has no lock file; `--locked` fails until the file exists.

```sh
rustup target add wasm32-unknown-unknown
cargo generate-lockfile
cargo build --locked --release --target wasm32-unknown-unknown
target_dir="${CARGO_TARGET_DIR:-target}"
wasm-tools component new "$target_dir/wasm32-unknown-unknown/release/example_node_action.wasm" -o plugin.wasm
wasm-tools validate plugin.wasm
rm -rf dist
mkdir dist
cp plugin.toml dist/plugin.toml
cp plugin.wasm dist/plugin.wasm
cp -R i18n dist/
cd dist
rm -f ../example-node-action.ofplugin
zip -X -D -9 -r ../example-node-action.ofplugin plugin.toml plugin.wasm i18n
cd ..
unzip -l example-node-action.ofplugin
```

Cargo writes the component input to `${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/<crate>.wasm`, where `CARGO_TARGET_DIR` defaults to `target/`. Cargo replaces each `-` in the crate name with `_`: this crate is `example-node-action`, so the file is `example_node_action.wasm`.

The package is `example-node-action.ofplugin` in this directory. It contains exactly `plugin.toml`, `plugin.wasm`, `i18n/en.json`, and `i18n/zh-CN.json`.

On a host without `zip`, run the commands above through `cp -R i18n dist/`, then create the archive with Python:

```sh
cd dist
rm -f ../example-node-action.ofplugin
python3 - <<'PY'
import zipfile

entries = ["plugin.toml", "plugin.wasm", "i18n/en.json", "i18n/zh-CN.json"]
with zipfile.ZipFile("../example-node-action.ofplugin", "w", zipfile.ZIP_DEFLATED) as archive:
    for entry in entries:
        archive.write(entry, entry)
PY
cd ..
python3 -m zipfile -l example-node-action.ofplugin
```

The Python archive contains only the listed entries, has no directory entries, and uses Deflated entries.

## Install and run

1. Open **Plugins**.
2. Choose **Install plugin…** and select `example-node-action.ofplugin`.
3. Review the permission dialog and choose **Install**.
4. Open a project, select a single image node, and open its context menu.
5. Choose **Plugin actions**, then **Tag image**. The action runs directly because it declares no network origins.

The action reads the node through `read-input` and calls `set-status` with `cancellable = true` before it does its work, then `clear-status`. While the status is set, the node card shows a status row with a cancel button. Cancelling interrupts the call and destroys the store; the host then attempts to deliver a `node-cancelled` event for the lease. The generation stays enabled: the next call creates a fresh store and runs `activate` again, so statics start from their initial values. Host calls attempted after cancellation return `plugins.cancelled` or `plugins.stale_handle`; the action treats both from `read-input`, `set-status`, and `clear-status` as a normal cancellation and returns without touching a revoked lease.

This example exercises the read, status, and cancellation flow only. WIT 1.0.0 has no host call that writes node output or project content, so the action does not persist a result; a real action would send the prompt to an approved origin with `host-http` instead.
````

## Example: Media Provider

`examples/plugins/mediaProvider` is a `media-provider-plugin` with one provider id. It keeps tasks in an in-memory table: `bind` returns a two-model catalog, `generate` returns a pending task, the first `resume` reports half progress, the second returns one inline artifact, `cancel` removes a waiting task and reports `already-finished` otherwise, and `price` and `balance` return fixed USD amounts. It performs no network access and stores no secrets.

`wit/plugin.wit` is byte-for-byte the listing in [The WIT Contract](#the-wit-contract).

| File | Purpose |
| --- | --- |
| `Cargo.toml` | Package metadata and dependencies |
| `plugin.toml` | Manifest with one media provider contribution |
| `src/lib.rs` | Plugin implementation |
| `i18n/en.json` | English labels |
| `i18n/zh-CN.json` | Simplified Chinese labels |
| `README.md` | Build, package, and install steps for this example |

### `Cargo.toml`

```toml
[package]
name = "example-media-provider"
version = "1.0.0"
edition = "2024"
publish = false

[lib]
crate-type = ["cdylib"]

[dependencies]
wit-bindgen = "=0.60.0"

[workspace]
```

### `plugin.toml`

```toml
schema_version = 1
id = "example.media-provider"
name = "Example Media Provider"
version = "1.0.0"
world = "media-provider-plugin"
wit_version = "1.0.0"

[permissions]

[contributions]

[[contributions.media_providers]]
id = "fake-media"
```

### `i18n/en.json`

```json
{
  "media.catalog": "Fake media provider"
}
```

### `i18n/zh-CN.json`

```json
{
  "media.catalog": "示例媒体提供方"
}
```

### `src/lib.rs`

```rust
wit_bindgen::generate!({
    path: "wit",
    world: "media-provider-plugin",
});

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

use exports::openflow::plugin::guest_lifecycle::Guest as LifecycleGuest;
use exports::openflow::plugin::guest_media_provider::{
    Artifact, Binding, CancelOutcome, Catalog, GenerateRequest, Guest as MediaProviderGuest,
    InlineArtifact, Poll, PriceRequest, Submission, TaskData,
};
use openflow::plugin::types::{Failure, HostEvent, MediaType};

const PROVIDER_ID: &str = "fake-media";
const IMAGE_MODEL: &str = "fake-image";
const VIDEO_MODEL: &str = "fake-video";
const POLLS_BEFORE_COMPLETION: u32 = 2;

struct Task {
    media_type: MediaType,
    prompt: String,
    polls: u32,
}

#[derive(Default)]
struct State {
    next_id: u64,
    tasks: BTreeMap<String, Task>,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::default()))
}

fn lock_state() -> MutexGuard<'static, State> {
    match state().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn failure(code: &str) -> Failure {
    Failure {
        code: code.to_owned(),
        detail_key: None,
    }
}

fn expected_model(media_type: &MediaType) -> Option<&'static str> {
    match media_type {
        MediaType::Image => Some(IMAGE_MODEL),
        MediaType::Video => Some(VIDEO_MODEL),
        MediaType::Audio => None,
    }
}

fn inline_bytes(prompt: &str) -> Vec<u8> {
    format!("fake media for: {prompt}").into_bytes()
}

struct Plugin;

impl LifecycleGuest for Plugin {
    fn activate() -> Result<(), Failure> {
        Ok(())
    }

    fn deactivate() {
        lock_state().tasks.clear();
    }

    fn on_host_event(_event: HostEvent) -> Result<(), Failure> {
        Ok(())
    }
}

impl MediaProviderGuest for Plugin {
    fn bind(binding: Binding) -> Result<Catalog, Failure> {
        if binding.provider_id != PROVIDER_ID {
            return Err(failure("plugins.permission_denied"));
        }
        Ok(Catalog {
            descriptor_json: r#"{"provider":"fake-media","models":[{"id":"fake-image","mediaType":"image"},{"id":"fake-video","mediaType":"video"}]}"#.to_owned(),
            model_schemas_json: r#"{"fake-image":{"prompt":{"type":"string"}},"fake-video":{"prompt":{"type":"string"}}}"#.to_owned(),
            legacy_mappings: Vec::new(),
        })
    }

    fn generate(request: GenerateRequest) -> Result<Submission, Failure> {
        let Some(expected) = expected_model(&request.media_type) else {
            return Err(failure("plugins.capability_unavailable"));
        };
        if request.model_id != expected {
            return Err(failure("plugins.permission_denied"));
        }
        let mut state = lock_state();
        state.next_id += 1;
        let remote_id = format!("{PROVIDER_ID}-{}", state.next_id);
        state.tasks.insert(
            remote_id.clone(),
            Task {
                media_type: request.media_type,
                prompt: request.prompt,
                polls: 0,
            },
        );
        Ok(Submission::Pending(TaskData {
            remote_id: Some(remote_id),
            extra_json: "{}".to_owned(),
        }))
    }

    fn resume(task: TaskData) -> Result<Poll, Failure> {
        let Some(remote_id) = task.remote_id else {
            return Err(failure("plugins.stale_handle"));
        };
        let mut state = lock_state();
        let (media_type, prompt) = {
            let Some(entry) = state.tasks.get_mut(&remote_id) else {
                return Err(failure("plugins.stale_handle"));
            };
            entry.polls += 1;
            if entry.polls < POLLS_BEFORE_COMPLETION {
                return Ok(Poll::Waiting(Some(0.5)));
            }
            (entry.media_type.clone(), entry.prompt.clone())
        };
        state.tasks.remove(&remote_id);
        let bytes = inline_bytes(&prompt);
        Ok(Poll::Completed(vec![Artifact::Inline(InlineArtifact {
            media_type,
            bytes,
        })]))
    }

    fn cancel(task: TaskData) -> Result<CancelOutcome, Failure> {
        let Some(remote_id) = task.remote_id else {
            return Ok(CancelOutcome::AlreadyFinished);
        };
        let mut state = lock_state();
        let finished = match state.tasks.get(&remote_id) {
            Some(entry) => entry.polls >= POLLS_BEFORE_COMPLETION,
            None => true,
        };
        if finished {
            return Ok(CancelOutcome::AlreadyFinished);
        }
        state.tasks.remove(&remote_id);
        Ok(CancelOutcome::Cancelled)
    }

    fn price(_request: PriceRequest) -> Result<Option<String>, Failure> {
        Ok(Some(r#"{"amount":"1.00","currency":"USD"}"#.to_owned()))
    }

    fn balance() -> Result<Option<String>, Failure> {
        Ok(Some(r#"{"amount":"10.00","currency":"USD"}"#.to_owned()))
    }
}

export!(Plugin);
```

### `README.md`

````markdown
# mediaProvider example

A `media-provider-plugin` that implements `bind`, `generate`, `resume`, `cancel`, `price`, and `balance` against an in-memory task table. It makes no network requests and contains no secrets.

## Files

| File | Contents |
| --- | --- |
| `Cargo.toml` | `cdylib` crate with `wit-bindgen` 0.60.0 |
| `src/lib.rs` | Plugin implementation |
| `wit/plugin.wit` | Host WIT 1.0.0, copied verbatim |
| `plugin.toml` | Manifest with one media provider contribution |
| `i18n/en.json` | English labels, required |
| `i18n/zh-CN.json` | Simplified Chinese labels |

## Build and package

Prerequisites: Rust 1.85 or newer with the `wasm32-unknown-unknown` target, `wasm-tools` from the 1.254 release line, and Info-ZIP `zip` or Python 3 with the standard `zipfile` module.

`cargo generate-lockfile` creates the `Cargo.lock` that `--locked` requires. Run it once before the first `--locked` build when the example has no lock file; `--locked` fails until the file exists.

```sh
rustup target add wasm32-unknown-unknown
cargo generate-lockfile
cargo build --locked --release --target wasm32-unknown-unknown
target_dir="${CARGO_TARGET_DIR:-target}"
wasm-tools component new "$target_dir/wasm32-unknown-unknown/release/example_media_provider.wasm" -o plugin.wasm
wasm-tools validate plugin.wasm
rm -rf dist
mkdir dist
cp plugin.toml dist/plugin.toml
cp plugin.wasm dist/plugin.wasm
cp -R i18n dist/
cd dist
rm -f ../example-media-provider.ofplugin
zip -X -D -9 -r ../example-media-provider.ofplugin plugin.toml plugin.wasm i18n
cd ..
unzip -l example-media-provider.ofplugin
```

Cargo writes the component input to `${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/<crate>.wasm`, where `CARGO_TARGET_DIR` defaults to `target/`. Cargo replaces each `-` in the crate name with `_`: this crate is `example-media-provider`, so the file is `example_media_provider.wasm`.

The package is `example-media-provider.ofplugin` in this directory. It contains exactly `plugin.toml`, `plugin.wasm`, `i18n/en.json`, and `i18n/zh-CN.json`.

On a host without `zip`, run the commands above through `cp -R i18n dist/`, then create the archive with Python:

```sh
cd dist
rm -f ../example-media-provider.ofplugin
python3 - <<'PY'
import zipfile

entries = ["plugin.toml", "plugin.wasm", "i18n/en.json", "i18n/zh-CN.json"]
with zipfile.ZipFile("../example-media-provider.ofplugin", "w", zipfile.ZIP_DEFLATED) as archive:
    for entry in entries:
        archive.write(entry, entry)
PY
cd ..
python3 -m zipfile -l example-media-provider.ofplugin
```

The Python archive contains only the listed entries, has no directory entries, and uses Deflated entries.

## Install and run

1. Open **Plugins**.
2. Choose **Install plugin…** and select `example-media-provider.ofplugin`.
3. Review the permission dialog and choose **Install**.

`media-provider-plugin` packages have no settings page and no node actions. Openflow verifies the package and its WIT ABI at install time. In this release the provider functions are reached through the host provider API rather than a product screen: `bind` returns a two-model catalog, `generate` returns a pending task with a `remote_id`, the first `resume` returns `waiting(0.5)`, the second returns one inline artifact, `cancel` removes a waiting task and reports `already-finished` for a completed or unknown task, and `price` and `balance` return USD amounts. The fake backend uses only the model id, the media type, and the prompt; it ignores the negative prompt, mode, parameters, and references.

The descriptor, model schema, price, and balance values are opaque JSON strings. They follow the shapes that the host ABI fixtures assert: `{"provider":"fake-media","models":[{"id":"fake-image","mediaType":"image"},{"id":"fake-video","mediaType":"video"}]}`, `{"fake-image":{"prompt":{"type":"string"}},"fake-video":{"prompt":{"type":"string"}}}`, and `{"amount":"1.00","currency":"USD"}`. The fake backend ignores `settings_json` and never performs I/O.
````

## Reference Sources

| Subject | Source |
| --- | --- |
| WIT contract (1.0.0, 1.3.0, 1.4.0) | `crates/plugins/wit/plugin.wit`, `crates/plugins/wit/v1_3/plugin.wit`, `crates/plugins/wit/v1_4/plugin.wit` |
| Manifest fields and constraints | `crates/plugins/src/manifest.rs` |
| Package validation | `crates/plugins/src/package.rs` |
| Declarative UI schema | `crates/plugins/src/ui_schema.rs` |
| Plugin ids, worlds, permissions, assistant contribution types, error codes, config types | `crates/plugins/src/contracts.rs` |
| Runtime limits, call purposes, hook instances, provider API | `crates/plugins/src/runtime.rs` |
| Assistant extension orchestration, switches, order, hooks, unpacked resources | `crates/app/src/plugin_assistant.rs`, `crates/app/src/adapters/plugin_agent_extensions.rs` |
| Plugin tools, commands, skills, teams | `crates/app/src/adapters/plugin_tool_provider.rs`, `crates/app/src/assistant_commands.rs`, `crates/app/src/adapters/skill_catalog.rs`, `crates/app/src/adapters/team_catalog.rs` |
| Prompt assembly, recording, before-turn and after-assistant integration | `crates/agent/src/context.rs`, `crates/agent/src/runtime.rs`, `crates/agent/src/extensions.rs`, `crates/agent/src/session.rs` |
| Acceptance fixtures for manifests, packages, UI, providers, and assistant extensions | `crates/plugins/tests/`, `crates/app/src/plugin_assistant.rs` tests, `crates/app/src/adapters/plugin_agent_extensions.rs` tests |
