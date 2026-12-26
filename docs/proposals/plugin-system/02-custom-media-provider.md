# Sprint B: Custom Media Providers

This sprint wires Wasm media providers into semantic project model listings, compilation, generation, pricing, and recovery. The [providers contract](../../architecture/modules/providers.md) defines domain types, task checkpoints, and the provider sources. Third-party integrations use Sprint A's `media-provider-plugin` world for request orchestration and response transformation; built-in Rust adapters keep their existing interfaces. The built catalog, lifecycle, settings, and recovery contracts are in [plugin authoring](../../plugins/authoring.md#media-provider), [app provider and model settings](../../architecture/modules/app.md#provider-and-model-settings), and [providers data format](../../architecture/modules/providers.md#data-format). Declarative template import and preview, single live test runs, and switching an existing provider between sources are out of scope for this release. The browser bridge does not participate in providers or DAG scheduling.

## Registration and Configuration

`crates/providers/src/contracts.rs::MediaProviderPlugin` defines `descriptor`, `parameter_schema`, `adapter_identity`, `generate`/`resume`/`cancel`/`price`/`balance`, and `legacy_task_data`. `ProviderRegistry` registers plugin adapters and declarative templates, and `crates/app/src/adapters/media_provider_plugin.rs::build_media_snapshot` binds the selected credentials and configuration. Preview, pricing, execution, recovery and settings query one immutable registry snapshot. Each `provider_id` activates at most one explicitly selected source, and a selection conflict retains the last working configuration. Recovery inspects the original source identity to decide recovery authority. Test injection routes through the same registry so pricing and execution adapters never diverge.

Persistence follows `settings.mediaProviderConfigs.<id>`, with a `source` object for an explicitly selected plugin provider carrying the package ID, contribution ID and package digest, while unknown fields in settings and legacy configs are preserved. The digest binds grants, registry snapshots and task adapter identities to the installed package bytes. Disabling a plugin immediately revokes new-task admission. Plugin rule configuration lives in the same provider entry; the plugin's own `config.fields` stays package-scoped.

Legacy TS providers remain listed with their effective file names, provider IDs, file hashes and configuration keys. Their files and raw `settings.mediaProviderConfigs.<id>` entries stay untouched on disk; the app does not execute them and offers explicit per-file deletion. A configured ID without an available source is shown as unavailable without deleting its configuration or credentials.

## Declarative Template Format (out of scope)

Template sources are not part of this release. This section records the proposed format for a later change.

A template is a single UTF-8 JSON document with `format` fixed to `openflow.media-provider-template`. Reject duplicate JSON keys at parse time and enforce closed field sets on protocol and schema objects. Validate the entire document before import and activation; any invalid syntax, model, schema, or protocol mapping rejects registration.

| Field | Contract |
| --- | --- |
| `format`, `id`, `models` | All required. `id` matches the registered provider ID. `models` is a non-empty array where each item requires `id`, `type` (`image`, `video`, or `audio`), and inline `schema`, with optional `label`; model IDs must be unique. Top-level `label`, `icon`, and `readme` are optional display metadata; optional `rules` defines provider connection fields per [Configuration Forms](#configuration-forms) |
| `models[].schema` | Requires `family`, `parameters`, `inputRoles`, `supportsNegativePrompt`, and `requiresPrompt` using the parameter and role structures below, taking `MediaType` from the model's explicit `type`. Empty arrays explicitly mean no capability. Reject duplicate parameter keys or role names, count overflows, invalid defaults, and illegal bounds. Convert each entry directly into `ModelParameterSchema` with `allow_unknown_parameters` fixed to `false` |
| `baseUrl`, `authentication`, `headers`, `assetOrigins` | Fixed service URL and authentication mode (`none`, `bearer`, or fixed-name `header`, with credentials injected by the host) are required. Optional fixed headers and extra asset origins are checked for name collisions, and credentials live outside the template. When `assetOrigins` is omitted, default to the `baseUrl` origin. Both service and asset origins are included in import grants |
| `operations`, `balance` | `operations` is required and grouped by media type. Every declared model type must define `generate` and may define `price`; top-level `balance` is optional per provider. Submissions use fixed relative `POST` paths; polling uses fixed relative `GET` or `POST` paths. Reuse existing constant and JSON Pointer mapping syntax, pre-validating mapped fields against operation inputs and model schemas. Synchronous responses map to ordered artifacts; asynchronous responses require a task ID, fixed poll operation, and mutually exclusive terminal-state mappings, reusing existing request and download security checks |

The template executor covers only fixed operations and data mapping. Model list, media types, operations, and schemas validate together, and each model's schema revision equals the full-template digest. Preview, pricing, semantic generation, and direct requests all share one explicit schema lookup and request validator. Built-in and Wasm adapters must likewise supply a schema for every callable model. Unknown models or missing schemas return `providers.schema_unavailable`. Reject unknown parameters, unknown roles, and out-of-range values before dispatch; declared defaults must pass the same type checks, and neither model type, provider metadata, nor inputs may trigger a generic or inferred schema.

The example below defines an image model accepting a text prompt and output count.

```json
{
  "format": "openflow.media-provider-template",
  "id": "example",
  "baseUrl": "https://example.invalid",
  "authentication": { "type": "bearer" },
  "models": [
    {
      "id": "image-1",
      "type": "image",
      "schema": {
        "family": "example",
        "parameters": [
          { "key": "n", "type": "integer", "minimum": 1, "maximum": 4, "default": 1 }
        ],
        "inputRoles": [],
        "supportsNegativePrompt": false,
        "requiresPrompt": true
      }
    }
  ],
  "operations": {
    "image": {
      "generate": {
        "request": {
          "method": "POST",
          "path": "images",
          "json": {
            "model": { "from": "/model" },
            "prompt": { "from": "/prompt" },
            "n": { "from": "/n" }
          }
        },
        "response": {
          "type": "sync",
          "assets": "/output",
          "assetUrl": "/url",
          "assetMimeType": "/mime"
        }
      }
    }
  }
}
```

## Wasm Adapter

`WasmMediaProvider` is built in [`crates/app/src/adapters/media_provider_plugin.rs`](../../../crates/app/src/adapters/media_provider_plugin.rs), keyed by `(provider_id, plugin_id, package_digest, connection_revision)`; the authoritative behavior is in [app provider and model settings](../../architecture/modules/app.md#provider-and-model-settings), [plugin media provider ABI](../../architecture/modules/plugins.md#plugin-worlds), and [providers data format](../../architecture/modules/providers.md#data-format). Resolve the selected configuration from `provider_settings.rs::hydrate_media_settings` and credential storage, stripping `apiKey`, `apiKeyRef`, authorization headers, tokens, and other sensitive fields. Instantiate a dedicated `Store` per configured instance and call `bind` inside a pure activation window, passing only the provider ID and non-sensitive fields declared in config. After validating the returned catalog, cache it as immutable Rust types that synchronously serve `descriptor`, `parameter_schema`, `adapter_identity`, and legacy task mappings on the trait. Evicted `Store`s can be rebuilt from the same binding while re-checking the catalog digest. Any plugin, config, or key change publishes a new snapshot and `Store` and revokes old credential injection. Tasks persist only the adapter identity and the host HMAC from `adapters/media_provider_plugin.rs::compute_connection_revision` (covering the provider id, adapter kind, non-secret connection config, and actual secret, with the package digest included in the adapter identity).

Reuse `crates/app/src/credentials.rs::SystemCredentialStore` and existing `apiKeyRef` settings; read legacy plaintext keys only for user-confirmed migration and existing compatibility paths. New configurations accept secrets solely through host-controlled secret inputs, coordinating settings CAS and OS credential writes via rollback-safe reference swaps so conflicts never overwrite active keys. `host-http.send(use-bound-auth=true)` is permitted only while the provider actor is handling `generate`, `resume`, `cancel`, `price`, or `balance` against the user-approved exact auth origin and path scope, with auth scheme or fixed header determined by configuration. The host strips guest-supplied auth and response headers and never forwards credentials across redirects or to asset CDNs; guests never see secrets, storage references, or other instances' data. Because authenticated upstream endpoints must still be trusted (their response bodies could echo received headers), bound readable responses, reject known credential echoes, disclose data destinations in grants, and enforce Sprint A permissions on both auth and asset egress. Plugins that need raw keys to sign arbitrary protocols require a separate credential-grant design.

### Wire Data and Conversion

| WIT Item | Host Mapping and Constraints |
| --- | --- |
| `guest-media-provider.catalog` | `descriptor-json` object contains `id`, `label`, `version`, `supportsPrice`, `supportsBalance`, `timeouts`, and `models`, plus optional `readme`, `rules`, and `auth`. `models` follows [provider model fields](../../architecture/modules/providers.md#data-format). `timeouts` uses `submitMs`, `taskMs`, `downloadMs` clamped to host policy. Inherits ID, model-uniqueness, and size validation from `ProviderRegistry::register_plugin` |
| `model-schemas-json` | Maps each model ID to `{family,mediaType,parameters,inputRoles,supportsNegativePrompt,requiresPrompt}`, covering every model declared in `catalog` with matching `mediaType`. Video models may add `promptPolicy`; see [prompt policy of a video model](../../plugins/authoring.md#prompt-policy-of-a-video-model). The host derives schema revision from a canonical digest and converts directly into per-model `ModelParameterSchema`. Parameters `{key,label?,type,required?,default?,creative?,valueMap?,minimum?,maximum?,maximumCharacters?,values?}` map to `ParameterSpec` and `ParameterValueType` (`integer`, `number`, `boolean`, `text`, `enumeration`), permitting only type-appropriate bounds and defaults. Roles `{role,mediaType?,minimum,maximum}` map to `InputRoleSpec` over host-known roles. `mode` validates against declared parameter or role constraints |
| `generate-request` | Validated prompt, parameters object, mode, negative prompt, reference media, and ordering from `MediaRequest`. `reference-order` holds zero-based indexes into `references`, allowing repeated references to the same asset in stable positions. Uploads stream on the host via media handles and multipart, validating size/MIME, role, and live file revision |
| `task-data` | `remote-id` maps verbatim to `ProviderTaskData.remote_id: Option<String>`. `extra-json` is a bounded object (max 16 KiB) holding only minimal recovery state; reject credentials, raw requests/responses, binary blobs, and file paths. A missing remote ID is valid; continue polling only when the adapter provides verifiable alternative recovery evidence, otherwise report `ResultUnknown` and never resubmit |
| `legacy-mapping` | Bounded top-level field mapping cached at activation. `format-id` matches a host-known legacy `providerData` format and reads job ID, model, and media type with type and size checks. Synchronous `legacy_task_data` returns a structure only when format discriminator, provider ID, and field checks all pass, and `None` otherwise; complex legacy conversions can be added explicitly later without blocking synchronous trait methods on Wasm calls |
| `submission`/`poll`/`cancel-outcome` | `pending` -> `Accepted`, `waiting` -> `Pending` (`null` or `0..=1` progress), `completed` -> `Complete`; only explicit remote failure or cancellation yields terminal failure/cancelled states. `cancelled` -> `Confirmed`, `unsupported` -> `NotCancellable`; `unconfirmed` or `already-finished` preserves known state and routes to recovery instead of fabricating cancellation |
| `artifact` | Remote HTTPS URL with optional expiry, verified per hop on the host against approved asset origins, connected IP, size, content, and MIME via `MediaClient`'s download/staging pipeline; each submission returns a stable order indexed by the host. Inline artifacts are allowed for small outputs (2 MiB per item and total) persisted by `InlineAssetDelivery`; larger outputs use streaming download |
| `price`/`balance` | `price` returns `null` or `{price,tips,totalAmount?}`. `balance` returns `null` or `{balance,unit,keyBalance,totalConsumption?,totalRecharge?}` where `keyBalance` is `{state,value?}` with `state` in `unavailable`/`unlimited`/`limited`. Numbers must be finite and within domain bounds. Missing price means unknown; unsupported balance maps to `providers.unsupported` |

Validate both catalog JSON payloads as UTF-8, max 256 KiB each, with closed field sets; cap `settings-json`, `parameters-json`, and `reference-metadata-json` at 64 KiB each. `reference-metadata-json` maps role names to arrays of `{mimeType,sizeBytes,width?,height?,duration?,frameRate?}` derived from `PriceReference`. Sprint B extends `connectors/src/web.rs::HttpRequest`'s byte body with bounded streaming multipart consuming only `app`-verified handles (prior to that, the runtime returns `plugins.capability_unavailable` for multipart). Future extension fields use new protocol versions. Templates and Wasm catalogs share `providers`'s domain schema parser and validator while determining model types from their respective input shapes; `plugins` stays opaque to domain data. Media configuration in the registry stores only controlled config and revisions, and `bind`, pricing, cancellation, and recovery all pull context from the instance binding.

## Invocation and Recovery

Keep `MediaClient::generate`/`resume` as the submission and polling orchestrator. Persist `Prepared` through `TaskCheckpointSink` before any remote call, persist provider evidence immediately on acceptance before polling, and persist result indexes and durable locations before downloading. Enforce a per-call guest deadline computed before dequeue (initial caps: 15 s for bind, 60 s for generate and resume, 30 s for cancel, 8 s for price, 20 s for balance), further bounded by the outer task's remaining budget and shared cancellation. `MediaClient` drives the full remote wait across polls, releasing the actor between polls; guests must never block across long waits or auto-retry submissions. Use host-recorded auth and HTTP dispatch evidence to separate confirmed non-submission (`NotSubmitted`) from uncertain submission: any trap, timeout, disconnect, or missing receipt on the submit path where transmission may have occurred returns `ResultUnknown`. Only `NotSubmitted` is safe to retry.

Recovery verifies published files and hashes first, then resolves an eligible adapter from the checkpoint's task and connection identity and calls `resume` rather than `generate`. When identities differ, default to the originally approved source and already-verified artifacts; a different adapter may take over polling only with explicit format-compatibility and account-match evidence under a new grant. Historical records without `remote_id` remain readable. Recovery operates on native semantic task checkpoints in `crates/app/src/media_generation.rs`, invoking an adapter via `MediaProviderPlugin::legacy_task_data` only when it explicitly maps known legacy `providerData` fields; unmappable legacy fields without verifiable artifacts remain `ResultUnknown`. Preserve `files`, unknown fields, expired-download refresh counters, and `verified_indices` deduplication. `app` handles project outputs through the semantic task ledger and publish transaction, persisting only permitted evidence and never secrets or raw responses.

## UI and User Experience

Preserve filtering, row selection, below-table details, and revision-based refresh in `crates/ui/src/settings/models.rs::MediaModelsPage`. `settings-media-models` uses E0 Reading width, `Surface`, `SectionHeader`, and a single scroll container, built with `AppTheme` and shared components with explicit loading, empty, error, and disabled states. Only the header `"Add provider" (models.media.add_provider)` button is Primary on the page. When a dialog opens, the background page is inert and the dialog has at most one Primary action. Place destructive actions in a danger zone below details; irreversible actions use `AppDialog`'s Destructive variant naming the target object and restoring focus to the trigger on cancel. All business actions go through `AppHandle`; views refresh from revisions and events, ignoring stale async results that do not match the current selection. [Screen specifications](../../design/SCREENS.md#settings) [Shared components](../../design/COMPONENTS.md#shared-components) [UI rules](../../../crates/ui/AGENTS.md)

### Adding Providers

1. **Entry point.** `"Add provider" (models.media.add_provider)` opens an `AppDialog` with `"Use a plugin provider" (models.media.use_plugin_provider)`. The choices list installed, enabled media contributions labeled by plugin name, provider label, version, and model count. The empty state and the choice dialog offer `"Open plugin settings" (models.media.open_plugin_settings)` to navigate to `settings-plugins`; the dialog closes before navigation and installation and enabling happen on the plugin page.
2. **Add and configure.** `Add` calls `SelectPlugin` with the chosen provider, plugin and package digest, closes the choice dialog, and opens the configure editor for the new provider. The editor validates the catalog rule fields, writes the selected source through `apply_media_provider_settings`, and refreshes the page from the returned revision.
3. **Out of scope.** Template file import, template preview, single live test runs, and switching an existing provider between built-in, template and plugin sources are not part of this release. The page shows the active source badge and does not offer a source switch. See [Configuring a provider](../../user-guide/en/10-models-connectors-and-plugins.md#configuring-a-provider).

### Source Selection

A provider has exactly one active source. Selecting a plugin source happens when a provider is added; built-in adapters and configured plugin sources are both listed with their source badge, but the page has no control for switching an existing provider to another source. Disabling, revoking or uninstalling a plugin removes its providers from new tasks and shows **Source disabled** with the plugin ID and failure reason; stored configuration and credentials stay until the provider is cleared, and recovery follows [Invocation and Recovery](#invocation-and-recovery). See [media models troubleshooting](../../user-guide/en/12-shortcuts-and-troubleshooting.md).

### Configuration Forms

Connection forms for Wasm media providers are declared via `ProviderDescriptor.rules` from the validated catalog, reusing `Field` and native secret inputs in `MediaModelsPage::open_configure_dialog`. Binding forms to `ProviderDescriptor.rules` keeps each provider connection separate when one multi-contribution plugin exposes several providers, while the plugin's own `config.fields` stays package-scoped. The accepted catalog rule shapes are in [plugin authoring](../../plugins/authoring.md#media-provider).

Each rule defines `field`, `type`, `label`, optional `required` (default `false`), and default `value`. Supported types are `input`, `number`, `boolean`, and `select` (mapping to text input, bounded numeric input, switch, and fixed-option `Select`), with optional `minimum`/`maximum` on numbers and non-empty `options: [{value,label}]` on selects. The host validates types, uniqueness, required values, and option bounds; a missing required value returns `providers.invalid_config`. Configure replaces the provider's stored rule fields with the submitted values, so clearing an optional field removes it. Configured secrets display as saved with an empty input box, preserving the existing secret on empty save; clearing a secret uses a separate danger-zone confirmation (`models.media.clear_credential`). Secret and auth fields are reserved and cannot be declared as rules.

Host copy uses `t!`. Plugin rule labels render verbatim as plain text, falling back to the field key when absent. Preserve third-party text verbatim, allowing truncation with full text inspectable in details. Surface pre-save validation errors in `Field::error`; on CAS conflict, retain the draft and prompt reloading current configuration.

### Model Table and Details

Keep the provider `Select`, media-type `SegmentedControl`, and `SimpleTable`. Show the source badge inside the provider cell, display the full source and model ID in details, and wrap filters and badges on narrow windows. Key row IDs by `(provider_id, model_id)` and preserve selection across active-source changes only if the same model ID still exists. Derive row status from the registry snapshot and configuration state.

| Status | Presentation and Interaction |
| --- | --- |
| Ready | Success badge. Requires an available source, valid schema, required config, and required grants; no-auth models can be ready immediately |
| Needs configuration | Neutral badge. Details list missing config or grants with a configure action |
| Schema unavailable / Unavailable | Warning badge (`models.media.schema_unavailable` / `models.media.not_callable`). Displays the reason and blocked capabilities, keeping known metadata for diagnostics while disabling compile and run actions |
| Source disabled | Neutral badge (`models.media.source_disabled`). Displays the last known active source and links to plugin settings or source selection without issuing requests |

Details reuse `refresh_balance` and `CostReminderEditor`. Ready providers that support balance allow manual refresh showing last-updated time and unit, disabling concurrent refreshes while pending; failures retain the last confirmed value marked stale (`models.media.balance_stale`), and async results must match source identity and connection revision. Cost reminders follow the existing settings contract for price-capable sources; when no reliable quote is available, show `"Price unknown" (models.media.price_unknown)`, keep the configured threshold intact, and explain that threshold comparison is unavailable for this run.

### Semantic Canvas and Task Recovery

`workspace/semantic_inspector.rs::SemanticInspector::generation_form` builds parameters, roles, required markers, and defaults from the selected model's schema, showing rule errors inline on fields. Source or model changes invalidate prior previews and quotes while retaining the edit draft and flagging incompatible parameters. `canvas/run_bar.rs::RunBar` previews run scope, active source, and price and submits on user confirmation, requiring re-quoting on stale quotes or source-revision changes and preserving the explicit cost-confirmation path when price is unknown. Generation cards display queued, submitting, polling, downloading, and writing states with determinate progress when known and indeterminate progress otherwise; cancellation goes through the task handle and shows cancelling until a real terminal state arrives.

Result unknown (`ResultUnknown`) renders a consistent Warning state on semantic node generation cards and run results via `canvas/nodes/semantic.rs`, showing the last confirmed stage, timestamp, any safely displayable remote task ID, and a clear notice that the request may have been submitted remotely. Available actions are fixed as follows.

| Action | Behavior |
| --- | --- |
| `"Check remote again" (node.run.check_remote)` | Calls `AppHandle::resume_semantic_generation` to query status and results only. Disabled with a reason if original grants or remote evidence are insufficient; shows progress while querying and retains unknown state and evidence on failure |
| `"Use verified file" (node.run.use_verified_file)` | Shown only when hash-verified staged files match the current task. Previews and selects via `canvas/candidate_strip.rs::CandidateStrip` and commits through the existing semantic adoption transaction; retains the card and pending files with diagnostics on a file conflict |
| `"Mark as failed" (node.run.mark_failed)` | Placed in the task details danger zone with a confirmation dialog explaining that this updates local status only and the remote task may still run and incur a charge (`node.run.mark_failed_scope`). Records local disposition while preserving remote evidence, log-safe fields, and artifacts without overwriting other runs |

Keep the same task ID throughout recovery. Never auto-resubmit from `ResultUnknown`; starting a fresh generation always goes through the run bar's explicit confirmation and cost prompt.

### Localization and UI Acceptance

Place new settings copy in `crates/ui/locales/settings_models.yml`, task copy in `canvas_nodes.yml`, and stable errors in `errors.yml`. The core new keys are listed below; cancel, save, balance refresh, cost reminders, ready, and needs-configuration reuse existing keys, and any additional visible copy (field labels, test warnings, danger confirmations) must be added in both languages within the same domain.

| Key | zh-CN | en |
| --- | --- | --- |
| `models.media.add_provider` | 添加供应商 | Add provider |
| `models.media.use_plugin_provider` | 使用插件供应商 | Use a plugin provider |
| `models.media.open_plugin_settings` | 打开插件设置 | Open plugin settings |
| `models.media.source` | 来源 | Source |
| `models.media.source_builtin` | 内置 | Built-in |
| `models.media.source_plugin` | 插件 · {name} {version} | Plugin · {name} {version} |
| `models.media.source_disabled` | 来源已停用 | Source disabled |
| `models.media.schema_unavailable` | 缺少 schema，无法调用 | Schema unavailable |
| `models.media.not_callable` | 不可调用 | Unavailable |
| `models.media.price_unknown` | 价格未知 | Price unknown |
| `models.media.balance_stale` | 余额为上次成功查询的数值 | Showing the last confirmed balance |
| `models.media.clear_credential` | 清除密钥 | Clear credential |
| `node.run.check_remote` | 再次检查远端 | Check remote again |
| `node.run.use_verified_file` | 采用已验证文件 | Use verified file |
| `node.run.mark_failed` | 标记为失败 | Mark as failed |
| `node.run.mark_failed_scope` | 仅更新本地状态，远端任务可能仍在运行并计费。 | This updates the local status. The remote task may still run and incur a charge. |

Capture `settings-media-models` and `settings-media-add-provider` with `ui_snapshot`, reusing the `settings-media-configure` and `settings-media-cost-reminder` overlays; the add-provider scene uses the installed 1.1 example fixture. Capture all eight combinations of Light/Dark × `zh-CN`/`en` × {1280×800, 960×700} using the fake providers, the installed fixture and isolated projects, verifying long labels, narrow-window focus, empty states, status tones, error paths, and post-close focus restoration. The template preview, template error, template testing and switch-source scenes are out of scope. [Snapshot commands and routes](../../../crates/ui/README.md)

## Implementation and Acceptance

| Milestone | Files and Wiring | Acceptance |
| --- | --- | --- |
| B1 · Templates and Sources (out of scope) | Template import, preview, test runs and source switching are not part of this release. The built page covers plugin provider selection only | Not applicable to this release |
| B2 · Wasm and Instance Binding | Reuse Sprint A WIT, `PluginHandle::provider`, `ProviderHandle`, and `HostServices`. `crates/app/src/adapters/media_provider_plugin.rs` converts catalogs/requests and validates connection fields; `credentials.rs` and `provider_settings.rs` route credentials and plugin source selection | `cargo test -p plugins --features test-support --test integration media_provider_v1_1::` and `cargo test -p app --features test-support --test integration media_provider_plugin::`. Offline component fixtures verify the 1.0 and 1.1 provider paths, secret isolation, and rollback on a failed settings write |
| B3 · Semantic Generation and Recovery | `crates/app/src/{semantic_run,media_generation,platform_entry,contracts}.rs` wires shared snapshots, pricing, cancellation, recovery, and local disposition. `crates/ui/src/workspace/semantic_inspector.rs`, `canvas/run_bar.rs`, `canvas/nodes/semantic.rs`, and `canvas/candidate_strip.rs` wire configured sources plus generation and recovery UX. Keep `PlatformPorts::with_semantic_media_provider` for test injection | `cargo test -p app --test integration -- semantic_generation_compile:: semantic_generation:: semantic_generation_ledger::`, `cargo test -p providers --test integration -- media_recovery:: media_download::`, `cargo test -p ui --test integration semantic_generation_ui::`. Verify absent `remote_id`, explicit legacy task mapping, missing submit receipt, post-switch drain of old tasks, disable/uninstall interruption, adoption of verified artifacts, and zero auto-resubmit on `ResultUnknown` |
| B4 · Media Settings and Legacy Removal | `crates/ui/src/settings/models.rs::MediaModelsPage` adds the add-provider, configure, status/source, and plugin-reload flows. Populate `crates/ui/locales/{settings_models,errors}.yml` and the snapshot entries. Legacy TS providers stay listed for safe deletion; their files and raw settings are preserved, and they are not executable sources | `cargo test -p app --test integration provider_settings::` and `cargo test -p ui --test integration -- style_hygiene:: i18n::`. In an isolated directory with sourceless configs and leftover `.ts` files, verify the registry ignores sourceless configs and settings round-trips preserve raw fields. Capture snapshots per [Localization and UI Acceptance](#localization-and-ui-acceptance) and verify focus and error paths |

Acceptance fixtures use temporary projects, bundled example schemas, fake credential stores, and controlled protocol replay without consuming real provider quotas. Live third-party environments such as Colab are verified independently in their own adapter repositories for protocol behavior, account authorization, and interruption semantics.
