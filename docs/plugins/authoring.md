# Plugin Authoring Guide

An Openflow plugin is a locally installed `.ofplugin` package: a ZIP archive with a TOML manifest, one WebAssembly Component that implements a single WIT world, and localization files. Openflow verifies the package and its ABI, shows the requested permissions for approval, and runs the component in a Wasmtime sandbox where every host call is limited by the manifest declaration, the approved grants, and the purpose of the current call.

This guide is self-contained. It defines the package format, every manifest field, the complete WIT contract, the declarative UI format, the localization format, the stable error codes, and the exact build, validation, packaging, install, and upgrade steps. It ends with three complete example plugins whose files can be copied into an empty directory and built without the Openflow repository.

## Plugin Worlds

A package declares exactly one world. The world fixes the host interfaces the component may import and the interfaces the component must export. All exports listed for a world are mandatory, whether or not the manifest contributes that capability. The manifest controls visibility and grants only.

| World | State in this release | Allowed imports | Mandatory exports | Allowed contributions |
| --- | --- | --- | --- | --- |
| `interactive-plugin` | Activatable | `host-core`, `host-node`, `host-http` in 1.0.0; add `host-kv` in 1.3.0 | `guest-lifecycle`, `guest-ui`, `guest-node-actions` | `settings_page`, `node_actions` |
| `media-provider-plugin` | Activatable | `host-core`, `host-http` in 1.0.0; `host-core`, `host-http`, `host-media` in 1.1.0 and 1.2.0 | `guest-lifecycle`, `guest-media-provider` | `media_providers` (at least one) |
| `browser-plugin` | Inspect-only | All `interactive-plugin` 1.0.0 allowed imports plus `host-browser` | `guest-lifecycle`, `guest-ui`, `guest-node-actions` | `settings_page`, `node_actions` |

Interactive packages may target `openflow:plugin@1.0.0` with the contract printed above or the additive `openflow:plugin@1.3.0` contract in [WIT 1.3.0 interactive packages](#wit-130-interactive-packages). Media provider packages may target `openflow:plugin@1.0.0` with the contract printed above, the additive `openflow:plugin@1.1.0` media-only contract in [WIT 1.1.0 media packages](#wit-110-media-packages), or the `openflow:plugin@1.2.0` contract in [WIT 1.2.0 media packages](#wit-120-media-packages). `browser-plugin` accepts `1.0.0` only. A package whose `wit_version` does not match the world is rejected with `plugins.incompatible_version`.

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
| `wasm-tools` | A release from the 1.254 line for 1.0.0 packages, or the 1.264 line for 1.1.0 packages |
| `zip` or Python | Info-ZIP `zip` 3.0 or a compatible implementation with `-X`, `-D`, `-9`, and `-r`, or Python 3 with the standard `zipfile` module |

The host compiles components with Wasmtime 51.0.1 and parses WIT with `wit-component` and `wit-parser` pinned to `=0.264.0` in the workspace `Cargo.toml`. Guest bindings from `wit-bindgen` 0.60.0 are built on the `wit-*` 0.254 line; the component binary format is versioned and validated by the host, so the 1.0.0 examples built with that line keep loading. For 1.1.0 media packages use a `wasm-tools` release from the 1.264 line so the guest bindings and the host parse the same WIT line. `wit-bindgen` 0.57.1 is built on 0.247 and 0.61 on 0.258; those are different lines and are not the tested pairing. Confirm the resolved line with:

```sh
cargo tree -p example-settings-page -i wit-parser
```

The host rejects a component whose binary encoding version is not 13. `wasm-tools` releases that emit encoding version 13 produce valid input; the package validator checks the first eight bytes of `plugin.wasm` (`\0asm` followed by `0d 00 01 00`).

## Project Layout

```text
my-plugin/
├── Cargo.toml
├── plugin.toml
├── src/lib.rs
├── wit/plugin.wit
└── i18n/
    ├── en.json
    └── zh-CN.json
```

`wit/plugin.wit` is the host contract printed in [The WIT Contract](#the-wit-contract). Copy it verbatim, including the package declaration and all three worlds, even when the package targets only one of them. `i18n/en.json` is mandatory. `i18n/<locale>.json` files for other locales are optional. Cargo build output, `src/`, `Cargo.toml`, and the WIT file are build inputs and must never appear inside the `.ofplugin` archive.

## The WIT Contract

`wit/plugin.wit` is the complete contract. It is identical for every package and must not be edited. The host selects the world named in `plugin.toml`. The file's SHA-256 is `e8c0f9401056c3d8d5a0c803f504ea5adb2a3f9c255f11f84de8a2e24605909b`; the three examples at the end of this guide ship exactly these bytes.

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
  list: func(prefix: string) -> result<list<string>, failure>;
}
```

A component built for 1.3.0 loads only under a 1.3.0 manifest; 1.0.0, 1.1.0 and 1.2.0 packages keep their existing behavior. The `node_write` and `storage` permissions are accepted only on `interactive-plugin` 1.3.0 manifests; declaring either on another world or version is rejected with `plugins.incompatible_version`.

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
| `wit_version` | string | yes | SemVer `1.0.0` for every world, `1.3.0` for `interactive-plugin` only, or `1.1.0` or `1.2.0` for `media-provider-plugin` only | `plugins.incompatible_version` |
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
| `node_write` | boolean | `false` | `write-prompt` for the node of the running action; `interactive-plugin` 1.3.0 only |
| `storage` | boolean | `false` | `host-kv.get`, `set`, `delete` and `list`; `interactive-plugin` 1.3.0 only |
| `browser_control_origins` | array of strings | empty | Browser tab control for `browser-plugin` only |
| `browser_external_origins` | array of strings | empty | Opening pages for `browser-plugin` only |
| `browser_signin_origins` | array of strings | empty | Signed-in sessions for `browser-plugin` only |
| `browser_attach` | boolean | `false` | Attaching project files for `browser-plugin` only |
| `browser_capture` | boolean | `false` | Capturing downloads for `browser-plugin` only |
| `loopback` | boolean | `false` | `host-http` requests to a confirmed `http://127.0.0.1:<port>` origin for `media-provider-plugin` 1.2.0 only |

Each origin entry is a complete origin URL, not a pattern. It must use `https`, contain no user name or password, no path other than `/`, no query, no fragment, and no port other than the default. The host must be a DNS name containing a dot; `localhost`, names ending in `.local`, IP addresses, and names with a leading or trailing dot are rejected. Entries are canonicalized to `https://host`. Duplicate entries collapse. Wildcards and subdomain matching do not exist: `https://api.example.com` does not allow `https://cdn.example.com` or `https://api.example.com:8443`.

`loopback` is a capability flag, not an origin list. It is accepted only for `media-provider-plugin` 1.2.0 packages. Approving it allows the provider to connect to one `http://127.0.0.1:<port>` origin that the user confirms per provider in its settings; the origin is never taken from the guest or from `network_origins`. A package that declares `loopback` with any other world or version is rejected with `plugins.incompatible_version`.

`node_write` and `storage` are capability flags accepted only for `interactive-plugin` 1.3.0 packages. A package that declares either with any other world or version is rejected with `plugins.incompatible_version`. The install confirmation shows **Can modify node prompts (undoable)** for `node_write` and **Store plugin data on this computer (up to 16 MiB)** for `storage`. Host calls without the approved permission return `plugins.permission_denied`.

The browser permissions are declared and displayed but cannot be exercised in this release because `browser-plugin` does not activate.

### Contributions

| Field | Type | Constraint |
| --- | --- | --- |
| `settings_page` | boolean | `interactive-plugin` or `browser-plugin` only; `true` requires a working `render-settings` export |
| `node_actions` | array of tables | `interactive-plugin` or `browser-plugin` only; each table has exactly `id`, `label_key`, and `node_types` |
| `media_providers` | array of tables | `media-provider-plugin` only; at least one entry; each table has exactly `id` |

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

`labelKey`, `a11yKey`, `placeholderKey`, and dynamic `text` are non-empty strings of at most 4096 characters. `labelKey` and `text` are mutually exclusive; text-bearing nodes (`heading`, `text`, `badge`, `callout`, and `select` options) require exactly one of them. Dynamic `text` renders as plain text only, without HTML or Markdown. `placeholderKey` is displayed as the multiline placeholder; single-line placeholders are not shown in this release. The host resolves each key against the package localization for the interface locale, then the base language, then `en`. An unresolved key is displayed as literal text only when it contains a space or starts with an uppercase letter; any other unresolved `labelKey` or `a11yKey` prevents the settings page from displaying. A literal fallback is not localized, as described in [Localization](#localization). Add every label and accessibility key to `i18n/en.json`. `button`, `switch` and `textInput` labels still accept only `labelKey`. All interactive components (`button`, `switch`, `textInput`, `select`) require `a11yKey`. `column`, `row`, `divider`, `list` and `progress` do not require either key.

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
| `plugins.incompatible_version` | `wit_version` is not `1.0.0`, not `1.3.0` on `interactive-plugin`, or not `1.1.0`/`1.2.0` on a media provider, or the component's imports and exports do not match the declared world or version. Unknown imports, missing exports, missing `host-media`, and mismatched signatures all fail ABI validation with this code. Also returned when `node_write` or `storage` is declared on a world or version other than `interactive-plugin` 1.3.0 |
| `plugins.not_newer` | An install would replace an existing plugin id with a version whose precedence is not strictly greater, or with the same version and different package bytes |
| `plugins.permission_denied` | A host call is outside the manifest declaration, the approved grants, or the current call purpose. Also returned for an undeclared provider id, a node action without the approved `node_read` grant, a `write-prompt` without the approved `node_write` grant, a `host-kv` call without the approved `storage` grant, and a status label that is not an exact key in `en.json` |
| `plugins.capability_unavailable` | The capability does not exist for this plugin: a settings page that was not declared, provider calls on a non-provider world, a browser world load, multipart HTTP, a bound-auth HTTP request, or an absent host facility |
| `plugins.resource_limit` | The guest exceeded 10,000,000 fuel units in one call, grew total linear memory beyond 64 MiB, exceeded the 10,000-element table limit or the 32-call queue, sent an HTTP request body larger than 2 MiB, or supplied a package file larger than 20 MiB |
| `plugins.trap` | The guest trapped: a panic, an `unreachable`, an out-of-bounds access, or an integer division by zero. The store is destroyed and the fault counts toward the generation latch; the call is not replayed |
| `plugins.timeout` | A call exceeded its deadline: 10 seconds for general calls, 120 seconds for a node action, or 5 seconds for activation. A timed-out node action discards the instance and counts as a fault |
| `plugins.cancelled` | The host cancelled the call, for example because the plugin was disabled, uninstalled, replaced, or the node action was cancelled. A cancelled call does not count as a fault |
| `plugins.legacy_unsupported` | Openflow reports it for legacy JavaScript plugin inventory entries, which are listed read-only; it never loads or runs them |
| `plugins.invalid_ui` | A UI tree exceeds a limit, contains an unknown component, key, or enumeration value, has duplicate ids or two primary buttons, has `labelKey` and `text` together or neither on a text-bearing node, has invalid `select` options or `rows`, or an event value does not match the node |
| `plugins.stale_handle` | A call targets a generation that is no longer active, a UI event uses an old revision, a node or media lease is no longer valid, or a node action id is no longer declared. In 1.3.0 a missing node lease returns `plugins.lease_expired` instead |
| `plugins.config_conflict` | `set-config` used an `expected-revision` that is not the current configuration revision |
| `plugins.node_conflict` | `write-prompt` used a stale `expected-revision` or the source prompt slice changed. The user's edit is kept |
| `plugins.node_busy` | The node is generating, or another plugin action is already running on the node |
| `plugins.plugin_busy` | The same plugin already runs another node action, or a settings event arrived while the plugin is busy |
| `plugins.lease_expired` | A 1.3.0 node action lease was cancelled, expired or revoked before the call |
| `plugins.invalid_input` | `write-prompt` text exceeds 100,000 characters, or writing it would introduce a new compilation diagnostic or break reference syntax. The file is left unchanged |
| `plugins.kv_limit_exceeded` | A KV key or value exceeds its limit, or the plugin's total KV data would exceed 16 MiB |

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
```

`plugin.toml` and `plugin.wasm` are required and live at the archive root, exactly once each. `i18n/<locale>.json` files are optional except `en`. `assets/**` entries are accepted and stored, but no host interface exposes them in this release. No other path is accepted: `src/`, `Cargo.toml`, `README.md`, `target/`, `dist/`, `.DS_Store`, `__MACOSX/`, and nested package directories are all rejected.

### Package Limits

| Limit | Value |
| --- | --- |
| Archive size | 20 MiB |
| Total uncompressed size | 20 MiB |
| Entries | 1–2000 |
| Path | 1024 bytes, at most 32 segments, each at most 255 bytes |
| Manifest | 64 KiB |
| Locale file | 256 KiB |

Entries must use UTF-8 names without backslashes, colons, or control characters. Absolute paths, empty segments, `.` and `..` segments, segments ending in a dot or space, and reserved Windows device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`, case-insensitive) are rejected. Paths that collide after case folding and Unicode NFC normalization are rejected, as are file and directory prefix conflicts such as `i18n` as a file and `i18n/en.json` as a child.

Compression must be Stored or Deflated. Stored entries must declare equal compressed and uncompressed sizes. Encrypted entries, symlinks, special files, ZIP64 archives, multi-volume archives, data descriptors with inconsistent headers, and CRCs that do not match are rejected. Directory entries are accepted only for `i18n`, `assets`, and below `assets/`; avoid them entirely.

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
4. Review the permission dialog. It names the package, the plugin ID, the version, the first 16 characters of the SHA-256 digest with a **Copy SHA-256** action, and every requested permission with its exact origins, or states that the plugin requests no permissions.
5. Choose **Install**. The plugin is copied into the Openflow data directory, its grants are stored, and it is activated.

The plugin card shows the name, id, version, status badge, enable switch, and a **Configure…** action when the package contributes a settings page. Disabling stops the plugin but keeps its approved permissions and configuration; enabling it again does not ask for approval. **Uninstall…** in the card menu stops the plugin and revokes its permissions while keeping the installed package copy, configuration, credentials and plugin KV data; a separate **Delete local data…** confirmation removes the package copy, configuration, credentials and plugin KV data.

Packages are local files and are not signed in this release. The SHA-256 digest in the dialog identifies the exact bytes that were verified and installed.

### Where the Contributions Appear

Settings pages open from **Configure…** on the plugin card, under **Settings > Plugins**. The page is rendered entirely from the plugin's declarative tree; it contains host-rendered headings, text, callouts, badges, buttons, switches, text inputs (including multiline), selects, lists, and progress bars. While the plugin runs a node action, its page shows the busy copy and reloads when the action finishes.

Node actions appear in the semantic node context menu under **Plugin actions** when exactly one node is selected, the plugin has the approved `node_read` permission, and the action lists that node's media type. Entries are greyed out while the node is generating, the node already runs a plugin action, or that plugin already runs an action on another node. If the action can contact network origins, Openflow first shows a confirmation that names the destinations; an action without destinations runs directly. While the action runs, the node card shows a read-only status row with the plugin label and, when the status is cancellable, a cancel button.

Media provider packages appear in the installed list and pass the same verification, but they contribute no settings page and no node actions. Their provider functions are reached through the host provider API; product screens do not call them in this release.

## Iterating and Upgrading

Rebuild, repackage, and install again. A package with the same plugin id replaces the installed one only when its SemVer precedence is strictly greater. Build metadata does not count: `1.0.0+build2` is not newer than `1.0.0+build1`, and `1.0.0-rc.1` is older than `1.0.0`. The same version with identical bytes is accepted as a reinstall; the same version with different bytes returns `plugins.not_newer`.

An upgrade requires permission approval again, even when the permission list is unchanged. Configuration for fields that still exist is carried over; fields removed from the new manifest are dropped and new fields take their defaults. If the new version fails validation or activation, the previous version, grants, and configuration are restored.

During development, either bump the patch version for each package or uninstall and reinstall. Uninstalling keeps configuration but removes the registration, so reinstalling starts the plugin from its manifest defaults rather than the retained values; permissions are always approved again.

## Common Rejections

| Code | Cause | Fix |
| --- | --- | --- |
| `plugins.invalid_package` | `plugin.wasm` is a core Wasm module, not a component | Run `wasm-tools component new` on the `cargo build` output |
| `plugins.invalid_package` | `plugin.wasm` is missing, duplicated, or not at the archive root | Include exactly one root `plugin.wasm` from `wasm-tools component new` |
| `plugins.incompatible_version` | An export is missing, a signature differs, or the component imports an unknown interface such as WASI | Implement every interface of the world; check `wasm-tools component wit` against the WIT contract |
| `plugins.invalid_package` | The archive contains `my-plugin/plugin.toml` instead of a root `plugin.toml` | Zip from inside the staging directory and name only `plugin.toml`, `plugin.wasm`, and `i18n` |
| `plugins.invalid_package` | Extra root entries such as `Cargo.toml`, `README.md`, `src/`, or `.DS_Store` | Include only the four allowed path kinds |
| `plugins.invalid_package` | Directory entries other than `i18n`, `assets`, and `assets/...` | Use `zip -D` |
| `plugins.invalid_package` | `i18n/en.json` is missing | Add it; `en` is mandatory |
| `plugins.invalid_package` | A node action `label_key` is missing from `en.json` | Add the exact key to `i18n/en.json` |
| `plugins.invalid_package` | A manifest key is misspelled or unknown, for example `wit-version` or `nodeActions` | Use the exact snake_case keys in this guide |
| `plugins.invalid_package` | `world` is `interactive` instead of `interactive-plugin` | Use one of the three exact world names |
| `plugins.incompatible_version` | `wit_version` is not `1.0.0`, not `1.3.0` on an interactive plugin, or not `1.1.0`/`1.2.0` on a media provider | Set `wit_version` to the contract the component was built against |
| `plugins.incompatible_version` | `node_write` or `storage` is declared on a non-1.3.0 or non-interactive manifest | Use `interactive-plugin` 1.3.0 or remove the permission |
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
| Activation timeout | 5 seconds |
| Deactivation timeout | 500 milliseconds |
| Fuel per call (interactive and browser) | 10,000,000 units |
| Fuel per call (media provider) | 1,000,000,000 units |
| Total linear memory per store (interactive and browser) | 64 MiB |
| Total linear memory per store (media provider) | 512 MiB |
| Wasm stack | 1 MiB |
| Queued calls per generation | 32 |
| In-flight calls per application | 8 normal calls plus 2 long media generate calls |
| Live plugin stores | 16 |
| Faults before the generation latches | 3 within 10 minutes |
| HTTP request and response | 2 MiB each outside provider calls; 128 MiB request and 64 MiB response during media provider calls, 128 MiB response for `send-staged` |
| Reference lease | 100 MiB per lease, 512 MiB per plugin generation, 30 minute lifetime |
| Host media read | 4 MiB per call |
| Staged file | 100 MiB per file, 8 files and 256 MiB per call |
| UI JSON, nodes, depth | 256 KiB, 512 nodes, 16 levels; `select` options up to 100; multiline `rows` 1–20 |
| Configuration object and each string field | 64 KiB and 4096 UTF-8 bytes; a `textInput` may hold up to 4096 characters before the stricter configuration cap applies |
| Plugin KV | Key 1–256 characters, value 256 KiB, total 16 MiB per plugin, `list` returns at most 1,000 keys |
| Node actions | One running action per node across plugins and one per plugin; 120 seconds timeout; cancellation within 1 second |

Any call that traps, times out, or is cancelled destroys the store. While the generation remains usable, the next call creates a fresh store and runs `activate` again. Cancellation does not count as a fault. A generation faults permanently after three counted faults within ten minutes; until then it remains usable. Disabling and enabling the plugin, or upgrading it, starts a new generation with a fresh fault count. Calls are never replayed automatically.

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
| WIT contract | `crates/plugins/wit/plugin.wit` |
| Manifest fields and constraints | `crates/plugins/src/manifest.rs` |
| Package validation | `crates/plugins/src/package.rs` |
| Declarative UI schema | `crates/plugins/src/ui_schema.rs` |
| Plugin ids, worlds, permissions, error codes, config types | `crates/plugins/src/contracts.rs` |
| Runtime limits, call purposes, provider API | `crates/plugins/src/runtime.rs` |
| Acceptance fixtures for manifests, packages, UI, and providers | `crates/plugins/tests/` |
