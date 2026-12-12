# Sprint B: Custom Media Providers

This sprint wires declarative templates and Wasm adapters into semantic project model listings, compilation, generation, pricing, and recovery. The [providers contract](../../architecture/modules/providers.md) defines domain types, task checkpoints, and the three provider sources. Third-party integrations use templates for fixed HTTP/JSON protocols and Sprint A's `media-provider-plugin` world for complex request orchestration or response transformation; built-in Rust adapters keep their existing interfaces. The browser bridge does not participate in providers or DAG scheduling.

## Registration and Configuration

`crates/providers/src/contracts.rs::MediaProviderPlugin` already defines `descriptor`, `parameter_schema`, `adapter_identity`, `generate`/`resume`/`cancel`/`price`/`balance`, and `legacy_task_data`. Reuse `ProviderRegistry::register_template`, `register_plugin`, `semantic_model_schema`, and `crates/providers/src/template.rs::TemplateAdapter`. Currently `crates/app/src/adapters/media_provider_plugin.rs::assemble_media_registry` accepts pre-built Rust trait objects without binding selected credentials and configuration to them, and semantic runs also use the single-injection `PlatformPorts::semantic_media_provider` path. In Sprint B, preview, pricing, execution, recovery, settings, and CLI all query one immutable registry snapshot. Each `provider_id` activates at most one explicitly selected source, retaining the last working configuration on selection conflict. Recovery inspects the original source identity to decide recovery authority. Test injection routes through the same registry so pricing and execution adapters never diverge.

Persistence follows `settings.mediaProviderConfigs.<id>`, adding explicit source and revision fields for the three source kinds: built-in ID, template digest, or package ID + contribution ID, while preserving unknown fields in settings and legacy configs. Template import previews ID, origins, authentication method, models, and operations first. On user confirmation, `app` writes `providerTemplates/<sha256>.json` and updates the source pointer via settings CAS. The SHA-256 digest covers the entire raw template bytes—models, inline schemas, network origins, and protocol mappings—and grants, registry snapshots, and task adapter identities all reference that single digest for an immutable document. Disabling or switching a source immediately revokes new-task admission. Template configuration is stored separately from Sprint A's plain plugin config.

Sprint B removes legacy TS provider support. Delete `crates/app/src/adapters/legacy_providers.rs::scan_providers` and `delete_provider`, remove the assembly hook in `provider_settings.rs`, and remove `MediaProviderSettings::legacy_providers`, `LegacyMediaProvider`, and `MediaProviderChange::RemoveLegacy`. In `crates/ui/src/settings/models.rs`, remove the `settings.legacy_providers()` section in `MediaModelsPage::render_page` along with `LegacyDeleteEditor`, `open_legacy_delete`, `delete_legacy`, and their copy. Existing `.ts` files remain untouched on disk while the app stops scanning or acting on them. Entries in `settings.mediaProviderConfigs.<id>` without an active source are skipped in settings display, registration, credential reads, and runtime execution while their raw JSON stays intact in `settings.json`, preserving unknown fields and sibling keys via path-scoped CAS.

Update [provider migration](../../architecture/modules/providers.md#provider-migration), [data format](../../architecture/modules/providers.md#data-format), and [requirements for other modules](../../architecture/modules/providers.md#requirements-for-other-modules) in `providers.md` alongside implementation. Remove legacy TS selection and directory-registration commitments from [app.md](../../architecture/modules/app.md)—including the corresponding `master` reference notes, `desktop/providerFile/*` under [legacy route entries](../../architecture/modules/app.md#legacy-route-entries), inventory text in [media recovery](../../architecture/modules/app.md#media-recovery), [provider and model settings](../../architecture/modules/app.md#provider-and-model-settings), and related public APIs, errors, and acceptance items—and clean up the corresponding controls in [ui.md media model settings](../../architecture/modules/ui.md#settings-sections). Historical task checkpoints, persisted outputs, and explicitly supported recovery mappings remain handled per [Invocation and Recovery](#invocation-and-recovery).

## Declarative Template Format

A template is a single UTF-8 JSON document with `format` fixed to `openflow.media-provider-template`. Reject duplicate JSON keys at parse time and enforce closed field sets on protocol and schema objects. Validate the entire document before import and activation; any invalid syntax, model, schema, or protocol mapping rejects registration.

| Field | Contract |
| --- | --- |
| `format`, `id`, `models` | All required. `id` matches the registered provider ID. `models` is a non-empty array where each item requires `id`, `type` (`image`, `video`, or `audio`), and inline `schema`, with optional `label`; model IDs must be unique. Top-level `label`, `icon`, and `readme` are optional display metadata; optional `rules` defines provider connection fields per [Configuration Forms](#configuration-forms) |
| `models[].schema` | Requires `family`, `parameters`, `inputRoles`, `supportsNegativePrompt`, and `requiresPrompt` using the parameter and role structures below, taking `MediaType` from the model's explicit `type`. Empty arrays explicitly mean no capability. Reject duplicate parameter keys or role names, count overflows, invalid defaults, and illegal bounds. Convert each entry directly into `ModelParameterSchema` with `allow_unknown_parameters` fixed to `false` |
| `baseUrl`, `authentication`, `headers`, `assetOrigins` | Fixed service URL and authentication mode (`none`, `bearer`, or fixed-name `header`, with credentials injected by the host) are required. Optional fixed headers and extra asset origins are checked for name collisions, and credentials live outside the template. When `assetOrigins` is omitted, default to the `baseUrl` origin. Both service and asset origins are included in import grants |
| `operations`, `balance` | `operations` is required and grouped by media type. Every declared model type must define `generate` and may define `price`; top-level `balance` is optional per provider. Submissions use fixed relative `POST` paths; polling uses fixed relative `GET` or `POST` paths. Reuse existing constant and JSON Pointer mapping syntax, pre-validating mapped fields against operation inputs and model schemas. Synchronous responses map to ordered artifacts; asynchronous responses require a task ID, fixed poll operation, and mutually exclusive terminal-state mappings, reusing existing request and download security checks |

The template executor covers only fixed operations and data mapping. Model list, media types, operations, and schemas validate together, and each model's schema revision equals the full-template digest. Preview, pricing, semantic generation, and direct requests all share one explicit schema lookup and request validator. Built-in and Wasm adapters must likewise supply a schema for every callable model. Unknown models or missing schemas return `providers.schema_unavailable`. Reject unknown parameters, unknown roles, and out-of-range values before dispatch; declared defaults must pass the same type checks, and neither model type, provider metadata, nor inputs may trigger a generic or inferred schema.

During Sprint B, update the [declarative media templates contract](../../architecture/modules/providers.md#declarative-media-templates) and [three request paths](../../architecture/modules/providers.md#three-request-paths) in `providers.md`, replacing the previous template format and dropping schema-less templates and their direct-call compatibility path. `ProviderRegistry::model_schema` already delegates to `semantic_model_schema`; Sprint B removes `TemplateAdapter::parameter_schema`'s fallback that synthesizes an `allow_unknown_parameters(true)` schema and aligns the corresponding data-format and acceptance clauses.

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

Add `WasmMediaProvider` in `app/src/adapters/media_provider_plugin.rs`, keyed by `(provider_id, plugin_id, package_digest, connection_revision)`. Resolve the selected configuration from `provider_settings.rs::hydrate_media_settings` and credential storage, stripping `apiKey`, `apiKeyRef`, authorization headers, tokens, and other sensitive fields. Instantiate a dedicated `Store` per configured instance and call `bind` inside a pure activation window, passing only the provider ID and non-sensitive fields declared in config. After validating the returned catalog, cache it as immutable Rust types that synchronously serve `descriptor`, `parameter_schema`, `adapter_identity`, and legacy task mappings on the trait. Evicted `Store`s can be rebuilt from the same binding while re-checking the catalog digest. Any plugin, config, or key change publishes a new snapshot and `Store` and revokes old credential injection. Tasks persist only the adapter identity and the host HMAC from `adapters/media_provider_plugin.rs::compute_connection_revision` (covering effective config, auth purpose, and actual secret, with package digest included in adapter identity).

Reuse `crates/app/src/credentials.rs::SystemCredentialStore` and existing `apiKeyRef` settings; read legacy plaintext keys only for user-confirmed migration and existing compatibility paths. New configurations accept secrets solely through host-controlled secret inputs, coordinating settings CAS and OS credential writes via rollback-safe reference swaps so conflicts never overwrite active keys. `host-http.send(use-bound-auth=true)` is permitted only while the provider actor is handling `generate`, `resume`, `cancel`, `price`, or `balance` against the user-approved exact auth origin and path scope, with auth scheme or fixed header determined by configuration. The host strips guest-supplied auth and response headers and never forwards credentials across redirects or to asset CDNs; guests never see secrets, storage references, or other instances' data. Because authenticated upstream endpoints must still be trusted (their response bodies could echo received headers), bound readable responses, reject known credential echoes, disclose data destinations in grants, and enforce Sprint A permissions on both auth and asset egress. Plugins that need raw keys to sign arbitrary protocols require a separate credential-grant design.

### Wire Data and Conversion

| WIT Item | Host Mapping and Constraints |
| --- | --- |
| `guest-media-provider.catalog` | `descriptor-json` object contains `id`, `label`, `version`, `models`, and optional `icon`, `readme`, `rules`, `supportsPrice`, `supportsBalance`, `timeouts`. `models` follows [provider model fields](../../architecture/modules/providers.md#data-format). `timeouts` uses `submitMs`, `taskMs`, `downloadMs` clamped to host policy. Inherits ID, model-uniqueness, and size validation from `ProviderRegistry::register_plugin` |
| `model-schemas-json` | Maps each model ID to `{family,mediaType,parameters,inputRoles,supportsNegativePrompt,requiresPrompt}`, covering every model declared in `catalog` with matching `mediaType`. The host derives schema revision from a canonical digest and converts directly into per-model `ModelParameterSchema`. Parameters `{key,type,required?,default?,creative?,valueMap?,minimum?,maximum?,maximumCharacters?,values?}` map to `ParameterSpec` and `ParameterValueType` (`integer`, `number`, `boolean`, `text`, `enumeration`), permitting only type-appropriate bounds and defaults. Roles `{role,mediaType?,minimum,maximum}` map to `InputRoleSpec` over host-known roles. `mode` validates against declared parameter or role constraints |
| `generate-request` | Validated prompt, parameters object, mode, negative prompt, reference media, and ordering from `MediaRequest`. `reference-order` holds zero-based indexes into `references`, allowing repeated references to the same asset in stable positions. Uploads stream on the host via media handles and multipart, validating size/MIME, role, and live file revision |
| `task-data` | `remote-id` maps verbatim to `ProviderTaskData.remote_id: Option<String>`. `extra-json` is a bounded object (max 16 KiB) holding only minimal recovery state; reject credentials, raw requests/responses, binary blobs, and file paths. A missing remote ID is valid; continue polling only when the adapter provides verifiable alternative recovery evidence, otherwise report `ResultUnknown` and never resubmit |
| `legacy-mapping` | Bounded top-level field mapping cached at activation. `format-id` matches a host-known legacy `providerData` format and reads job ID, model, and media type with type and size checks. Synchronous `legacy_task_data` returns a structure only when format discriminator, provider ID, and field checks all pass, and `None` otherwise; complex legacy conversions can be added explicitly later without blocking synchronous trait methods on Wasm calls |
| `submission`/`poll`/`cancel-outcome` | `pending` -> `Accepted`, `waiting` -> `Pending` (`null` or `0..=1` progress), `completed` -> `Complete`; only explicit remote failure or cancellation yields terminal failure/cancelled states. `cancelled` -> `Confirmed`, `unsupported` -> `NotCancellable`; `unconfirmed` or `already-finished` preserves known state and routes to recovery instead of fabricating cancellation |
| `artifact` | Remote HTTPS URL with optional expiry, verified per hop on the host against approved asset origins, connected IP, size, content, and MIME via `MediaClient`'s download/staging pipeline; each submission returns a stable order indexed by the host. Inline artifacts are allowed for small outputs (2 MiB per item and total) persisted by `InlineAssetDelivery`; larger outputs use streaming download |
| `price`/`balance` | `price` returns `null` or `{price,tips,totalAmount?}`. `balance` returns `null` or `{balance,unit,keyBalance,totalConsumption?,totalRecharge?}` where `keyBalance` is `{state,value?}` with `state` in `unavailable`/`unlimited`/`limited`. Numbers must be finite and within domain bounds. Missing price means unknown; unsupported balance maps to `providers.unsupported` |

Validate both catalog JSON payloads as UTF-8, max 256 KiB each, with closed field sets; cap `settings-json`, `parameters-json`, and `reference-metadata-json` at 64 KiB each. `reference-metadata-json` maps role names to arrays of `{mimeType,sizeBytes,width?,height?,duration?,frameRate?}` derived from `PriceReference`. Sprint B extends `connectors/src/web.rs::HttpRequest`'s byte body with bounded streaming multipart consuming only `app`-verified handles (prior to that, the runtime returns `plugins.capability_unavailable` for multipart). Future extension fields use new protocol versions. Templates and Wasm catalogs share `providers`'s domain schema parser and validator while determining model types from their respective input shapes; `plugins` stays opaque to domain data. Media configuration in the registry stores only controlled config and revisions, and `bind`, pricing, cancellation, and recovery all pull context from the instance binding.

## Invocation and Recovery

Keep `MediaClient::generate`/`resume` as the submission and polling orchestrator. Persist `Prepared` through `TaskCheckpointSink` before any remote call, persist provider evidence immediately on acceptance before polling, and persist result indexes and durable locations before downloading. Enforce a per-call guest deadline computed before dequeue (initial caps: 30 s for submit/poll/cancel, 8 s for price, 20 s for balance), further bounded by the outer task's remaining budget and shared cancellation. `MediaClient` drives the full remote wait across polls, releasing the actor between polls; guests must never block across long waits or auto-retry submissions. Use host-recorded auth and HTTP dispatch evidence to separate confirmed non-submission (`NotSubmitted`) from uncertain submission: any trap, timeout, disconnect, or missing receipt on the submit path where transmission may have occurred returns `ResultUnknown`. Only `NotSubmitted` is safe to retry.

Recovery verifies published files and hashes first, then resolves an eligible adapter from the checkpoint's task and connection identity and calls `resume` rather than `generate`. When identities differ, default to the originally approved source and already-verified artifacts; a different adapter may take over polling only with explicit format-compatibility and account-match evidence under a new grant. Historical records without `remote_id` remain readable. Recovery operates on native semantic task checkpoints in `crates/app/src/media_generation.rs`, invoking an adapter via `MediaProviderPlugin::legacy_task_data` only when it explicitly maps known legacy `providerData` fields; unmappable legacy fields without verifiable artifacts remain `ResultUnknown`. Preserve `files`, unknown fields, expired-download refresh counters, and `verified_indices` deduplication. `app` handles project outputs through the semantic task ledger and publish transaction, persisting only permitted evidence and never secrets or raw responses.

## UI and User Experience

Preserve filtering, row selection, below-table details, and revision-based refresh in `crates/ui/src/settings/models.rs::MediaModelsPage`. `settings-media-models` uses E0 Reading width, `Surface`, `SectionHeader`, and a single scroll container, built with `AppTheme` and shared components with explicit loading, empty, error, and disabled states. Only the header `"Add provider" (models.media.add_provider)` button is Primary on the page. When a dialog opens, the background page is inert and the dialog has at most one Primary action. Place destructive actions in a danger zone below details; irreversible actions use `AppDialog`'s Destructive variant naming the target object and restoring focus to the trigger on cancel. All business actions go through `AppHandle`; views refresh from revisions and events, ignoring stale async results that do not match the current selection. [Screen specifications](../../design/SCREENS.md#settings) [Shared components](../../design/COMPONENTS.md#shared-components) [UI rules](../../../crates/ui/AGENTS.md)

### Adding Providers and Test Runs

1. **Entry point.** `"Add provider" (models.media.add_provider)` opens an `AppDialog` with a two-option `SegmentedControl`: `"Import template file" (models.media.import_template)` or `"Use a plugin provider" (models.media.use_plugin_provider)`. The template tab opens a local JSON picker via `app`'s `Dialogs` (cancelling returns to the tab). The plugin tab uses a `Select` listing installed, enabled media contributions labeled by plugin name, provider ID, and package version, showing whether required permissions are granted. Both the empty state and populated state offer `"Open plugin settings" (models.media.open_plugin_settings)` to navigate to `settings-plugins`, closing the dialog before navigation; installation and enabling happen on Sprint A's plugin page. Selection and preview swap content within the same dialog.
2. **Template preview.** Selecting a file shows a loading state, then renders three `FormSection` blocks inside the same dialog: identity and connection (provider ID, label, service origin, asset origins, authentication type); a model table (ID, name, media type, plus summaries of required parameters, defaults, valid bounds, and required reference roles, expanding the full schema on row selection); and supported operations (sync/async generate, poll, price, and balance per media type). Preview binds to a validated immutable draft tied to the digest and current settings revision; confirming import never re-reads the file path.
3. **Validation failures.** Show the first error and total error count in an `InlineAlert`, listing each error with its JSONPath (for example `$.models[0].schema.parameters[1].default`) and stable error code `providers.invalid_config`. Attach `Field::error` where a preview field can be pinpointed, or root path `$` with line and column on parse failure. Host-generated messages must not echo field values or raw parser errors. Disable confirm and test run, allowing only choosing another file or cancelling, with zero partial writes to config, grants, or directories.
4. **Single live test run.** `"Test" (models.media.template_test)` is an Outline action. The user picks a model in preview, enters `"Test prompt" (models.media.template_test_prompt)`, required model parameters, and a host-masked secret (omitted when authentication is `none`). Display the target origin, potential charge warning (`models.media.template_test_cost`), and cancellation billing risk right next to the button. Only on explicit click does the host issue one generation request under the draft grant, setting output count to 1 when supported. Models requiring reference media display required roles from the schema with per-role native file pickers (`models.media.template_test_reference`); accept only explicit assets supported by the template that pass size, MIME, and role checks, showing selected filenames and destination origin before upload, and disable test run with a concrete reason if anything is missing or unmappable. Fully statically validated templates may also be confirmed for import directly without running a test.
5. **Test run states.** Preview verified synchronous results via `MediaFrame` or the existing media player. For asynchronous runs, show `StageProgress` (submit, poll, download) and `"Cancel test" (models.media.template_test_cancel)` in the same dialog. After a single submission, poll per template within host deadlines; cancelling stops local requests and waits, while explicitly warning that the remote task may still run and incur a charge (`models.media.template_test_remote_pending`). If the submission receipt is lost or times out with unknown remote state, display result unknown (`ResultUnknown`) with any known remote task ID and show the cost warning again before any subsequent test run. Localize mapped errors via `error.<code>`. Use ephemeral credentials, in-memory task evidence, and host-managed temporary artifacts throughout—never persist templates, grants, system credentials, or project ledger entries before confirmation, and release all ephemeral objects on draft change, cancel, or close. Prevent duplicate clicks while running and enforce explicit cancellation on exit. Only `"Confirm import" (models.media.template_confirm_import)` atomically publishes the source and configuration, with an option to save the entered secret to the system credential store.

### Source Selection and Mid-Run Changes

When a provider ID has multiple candidates across built-in, template digests, or plugin contributions, render a `Select` in the `"Source" (models.media.source)` `SettingRow` of the details pane (read-only when only one source exists). Label candidates `"Built-in" (models.media.source_builtin)`, `"Template · {digest}" (models.media.source_template)` (first 12 hex characters), or `"Plugin · {name} {version}" (models.media.source_plugin)`, with full identifiers inspectable and `"Active" (models.media.source_active)` marking the live source. Choosing a candidate only stages a pending switch; clicking `"Switch source" (models.media.switch_source)` validates permissions, instance, schema, and current revision, guiding the user through missing credentials or required fields in the same dialog. On validation or write failure, the previous selection, credentials, and registry snapshot remain active. Confirming an additional template or plugin contribution for an ID that already has an active source registers it as a candidate without switching the active source.

| Action | New Tasks | In-Flight Tasks and Recovery |
| --- | --- | --- |
| Switch source | Publishes a new snapshot and invalidates prior quotes; recompile and re-quote before starting | Already-submitted tasks retain their original source, connection revision, and live grant strictly to finish polling, downloading, or cancelling; un-dispatched plans stop and require re-quoting. Recovery uses only the original identity's grant evidence or verified artifacts; compatible takeover follows [Invocation and Recovery](#invocation-and-recovery) |
| Disable or revoke | Removes from callable list and displays the reason on affected nodes | Displays the affected task count (`models.media.source_active_tasks`) before confirmation. Once applied, halts the plugin generation and its network operations and clears local waits while keeping published/verified artifacts and task evidence. Show cancelled only upon remote cancel confirmation; otherwise show result unknown (`ResultUnknown`) when submission may have occurred |
| Uninstall plugin | Uninstalled from Sprint A's plugin management page. Prompt explicit selection if fallback candidates exist; remove IDs with no candidates from the settings table and mark referencing canvas nodes as source unavailable | Uses the same teardown policy as revocation without auto-switching to another candidate. Recovery under the original grant still requires a matching available instance or falls back to already-verified artifacts |

Routine source switches let in-flight runs finish under their existing live grants; revoking that grant immediately applies the disable rules. Show impact in the corresponding host danger zone for disable, revocation, uninstall, or config-clear actions while keeping saved outputs and historical evidence visible.

### Configuration Forms

Connection forms for both templates and Wasm media providers are declared via `ProviderDescriptor.rules` (mapped from top-level `rules` in templates and from the validated catalog in Wasm plugins), reusing `Field` and native secret inputs in `MediaModelsPage::open_configure_dialog`. Binding forms to `ProviderDescriptor.rules` keeps each provider/source connection separate—essential when one multi-contribution plugin exposes several providers—while Sprint A's `config.fields` stays package-scoped.

Each rule defines `field`, `type`, optional `label`, `description`, `required`, and default `value`. Supported types are `input`, `number`, `boolean`, and `select` (mapping to text input, bounded numeric input, switch, and fixed-option `Select`), with optional `minimum`/`maximum` on numbers and non-empty `options: [{value,label}]` on selects. The host validates types, uniqueness, defaults, and option bounds. Secret inputs follow the authentication contract; rules may not declare host-reserved secret or auth fields. Configured secrets display as saved with an empty input box, preserving the existing secret on empty save; clearing a secret uses a separate danger-zone confirmation (`models.media.clear_credential`). Switching sources for the same ID scopes config and credentials by source and auth origin, never sending an old secret to a new origin automatically.

Host copy uses `t!`. Plugin `titleKey` and description keys resolve from the package dictionary using Sprint A fallback rules; template labels, descriptions, and model names render verbatim as plain text, falling back to field key or model ID when absent. Preserve third-party text verbatim, allowing truncation with full text inspectable in details. Surface pre-save validation errors in `Field::error`; on CAS conflict, retain the draft and prompt reloading current configuration.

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
| `"Use verified file" (node.run.use_verified_file)` | Shown only when hash-verified staged files match the current task. Previews and selects via `canvas/candidate_strip.rs::CandidateStrip` and commits through the existing semantic adoption transaction; retains the card and pending files with diagnostics on staleness or conflict |
| `"Mark as failed" (node.run.mark_failed)` | Placed in the task details danger zone with a confirmation dialog explaining that this updates local status only and the remote task may still run and incur a charge (`node.run.mark_failed_scope`). Records local disposition while preserving remote evidence, log-safe fields, and artifacts without overwriting other runs |

Keep the same task ID throughout recovery. Never auto-resubmit from `ResultUnknown`; starting a fresh generation always goes through the run bar's explicit confirmation and cost prompt.

### Localization and UI Acceptance

Place new settings copy in `crates/ui/locales/settings_models.yml`, task copy in `canvas_nodes.yml`, and stable errors in `errors.yml`. The core new keys are listed below; cancel, save, balance refresh, cost reminders, ready, and needs-configuration reuse existing keys, and any additional visible copy (field labels, test warnings, danger confirmations) must be added in both languages within the same domain.

| Key | zh-CN | en |
| --- | --- | --- |
| `models.media.add_provider` | 添加供应商 | Add provider |
| `models.media.import_template` | 导入模板文件 | Import template file |
| `models.media.use_plugin_provider` | 使用插件供应商 | Use a plugin provider |
| `models.media.open_plugin_settings` | 打开插件设置 | Open plugin settings |
| `models.media.template_preview` | 模板预览 | Template preview |
| `models.media.template_service_origin` | 服务来源 | Service origin |
| `models.media.template_asset_origins` | 产物来源 | Asset origins |
| `models.media.template_authentication` | 认证方式 | Authentication |
| `models.media.template_operations` | 支持的操作 | Supported operations |
| `models.media.template_field_error` | {path}：{message}（{code}） | {path}: {message} ({code}) |
| `models.media.template_test` | 测试 | Test |
| `models.media.template_test_prompt` | 测试提示词 | Test prompt |
| `models.media.template_test_cost` | 测试会向 {origin} 发送一次生成请求，可能产生费用。 | The test sends one generation request to {origin} and may incur a charge. |
| `models.media.template_test_reference` | 选择{role}参考媒体 | Choose reference media for {role} |
| `models.media.template_test_cancel` | 取消测试 | Cancel test |
| `models.media.template_test_remote_pending` | 已停止本地等待，远端任务可能继续运行并计费。 | Local waiting has stopped. The remote task may still run and incur a charge. |
| `models.media.template_confirm_import` | 确认导入 | Confirm import |
| `models.media.source` | 来源 | Source |
| `models.media.source_builtin` | 内置 | Built-in |
| `models.media.source_template` | 模板 · {digest} | Template · {digest} |
| `models.media.source_plugin` | 插件 · {name} {version} | Plugin · {name} {version} |
| `models.media.source_active` | 当前使用 | Active |
| `models.media.switch_source` | 切换来源 | Switch source |
| `models.media.source_disabled` | 来源已停用 | Source disabled |
| `models.media.source_active_tasks` | 此来源有 {count} 个进行中的任务。 | This source has {count} active tasks. |
| `models.media.schema_unavailable` | 缺少 schema，无法调用 | Schema unavailable |
| `models.media.not_callable` | 不可调用 | Unavailable |
| `models.media.price_unknown` | 价格未知 | Price unknown |
| `models.media.balance_stale` | 余额为上次成功查询的数值 | Showing the last confirmed balance |
| `models.media.clear_credential` | 清除密钥 | Clear credential |
| `node.run.check_remote` | 再次检查远端 | Check remote again |
| `node.run.use_verified_file` | 采用已验证文件 | Use verified file |
| `node.run.mark_failed` | 标记为失败 | Mark as failed |
| `node.run.mark_failed_scope` | 仅更新本地状态，远端任务可能仍在运行并计费。 | This updates the local status. The remote task may still run and incur a charge. |

Capture `settings-media-models`, `settings-plugins`, `semantic-inspector`, and `semantic-generation` with `ui_snapshot`, reusing the `settings-media-configure` and `settings-media-cost-reminder` overlays. Add new capture entries to the existing snapshot harness for `settings-media-add-provider`, `settings-media-template-preview`, `settings-media-template-error`, `settings-media-template-testing`, `settings-media-switch-source`, and `semantic-generation-result-unknown`. The preview scene includes a completed offline test-run result, the switch scene includes all three source candidates for one ID, and the recovery card includes adoptable staged artifacts. Capture all eight combinations of Light/Dark × `zh-CN`/`en` × {1280×800, 960×700} using existing fake providers and isolated projects, verifying long labels, narrow-window focus, empty states, status tones, error paths, and post-close focus restoration. Live test runs are triggered only by explicit user action in the import dialog. [Snapshot commands and routes](../../../crates/ui/README.md)

## Implementation and Acceptance

| Milestone | Files and Wiring | Acceptance |
| --- | --- | --- |
| B1 · Templates and Sources | `crates/providers/src/{template,contracts}.rs` parses inline schemas, validates connection fields, and removes `TemplateAdapter::parameter_schema`'s permissive fallback. `crates/app/src/{provider_settings,adapters/media_provider_plugin}.rs` wires source snapshots, import pre-checks, single test runs, and import confirmation | `cargo test -p providers --test template_adapter --test semantic_requests`. Cover sync/async, price/balance, missing or invalid schemas, unknown models/parameters, URL and auth field collisions, and digest changes when only the schema changes. Verify missing schemas send zero requests and cancelling/closing a test run persists no template or secret, using controlled responses |
| B2 · Wasm and Instance Binding | Reuse Sprint A WIT, `PluginHandle::provider`, `ProviderHandle`, and `HostServices`. `crates/app/src/adapters/media_provider_plugin.rs` converts catalogs/requests and validates connection fields; `credentials.rs` and `provider_settings.rs` route credentials and source switching | `cargo test -p providers --test plugin_port` and `cargo test -p app --test provider_settings`. Offline component fixtures verify two provider IDs, secret isolation, and rollback on failed source switch using controlled HTTP responses |
| B3 · Semantic Generation and Recovery | `crates/app/src/{semantic_run,media_generation,platform_entry,contracts}.rs` wires shared snapshots, pricing, cancellation, recovery, and local disposition. `crates/ui/src/workspace/semantic_inspector.rs`, `canvas/run_bar.rs`, `canvas/nodes/semantic.rs`, and `canvas/candidate_strip.rs` wire configured sources plus generation and recovery UX. Keep `PlatformPorts::with_semantic_media_provider` for test injection | `cargo test -p app --test semantic_generation_compile --test semantic_generation --test semantic_generation_ledger`, `cargo test -p providers --test media_recovery --test media_download`, `cargo test -p ui --test semantic_generation_ui`. Verify absent `remote_id`, explicit legacy task mapping, missing submit receipt, post-switch drain of old tasks, disable/uninstall interruption, adoption of verified artifacts, and zero auto-resubmit on `ResultUnknown` |
| B4 · Media Settings and Legacy Removal | `crates/ui/src/settings/models.rs::MediaModelsPage` adds add-provider, preview/test-run, configure, and switch flows. Populate `crates/ui/locales/{settings_models,canvas_nodes,errors}.yml` and snapshot entries. Remove legacy TS provider hooks in `legacy_providers.rs`, `adapters.rs`, `provider_settings.rs`, and `contracts.rs` and update module specs | `cargo test -p app --test provider_settings` and `cargo test -p ui --test style_hygiene --test i18n`. In an isolated directory with sourceless configs and leftover `.ts` files, verify no legacy UI entry points appear, the registry ignores sourceless configs, and settings round-trips preserve raw fields. Capture snapshots per [Localization and UI Acceptance](#localization-and-ui-acceptance) and verify cancellation, focus, and cost warnings |

Acceptance fixtures use temporary projects, bundled example schemas, fake credential stores, and controlled protocol replay without consuming real provider quotas. Live third-party environments such as Colab are verified independently in their own adapter repositories for protocol behavior, account authorization, and interruption semantics.
