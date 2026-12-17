# `providers`

> Priority: P1　Owner agent: unassigned　Type: business crate　Location: `crates/providers/`

## Responsibilities

The entire network layer that talks to model providers, excluding sessions and the interface.

- **Text models**: send requests per protocol (`openai-completions`, `openai-responses`, `anthropic-messages`), stream responses, assemble tool-call fragments, thinking deltas, usage statistics, cancellation.
- **Image, video and audio generation**: a unified request shape; submit, poll, download, resume, cancel; each task has independent progress and results. Media adapter sources include built-in Rust, declarative templates and Wasm plugins.
- **Provider configuration**: custom providers (address, key, headers, protocol, model list, reasoning level mapping, context limits), text model list fetching.
- **Price and balance**: read-only pre-generation estimates, account balance queries.
- **Model capabilities**: context window, maximum output, reasoning levels, and the inference rules of the built-in model catalog.
- **Provider extension port**: when third-party provider adapters are supplied as Wasm plugins, they connect through the trait defined by this module (implemented by `app` adapting `plugins`).

## master reference

Paths are relative to the repository root; view them with `git show master:<path>`.

| Path | Content | Keep | Discard |
|---|---|---|---|
| `apps/server/src/utils/ai/provider.ts` | Text provider configuration structures `providerSchema`, `getProviderBaseUrl`, reasoning levels, model limits | Configuration fields (`apiUrl`, `apiKey`, `headers`, `protocol`, `maxRequestImageBytes`, `maxRequestBytes`, `models[]` with `id`, `label`, `contextWindow`, `maxOutputTokens`, `reasoningEfforts`); header validation (valid names, no case-insensitive duplicates); `getProviderBaseUrl` normalization (strip the trailing slash; for Anthropic strip a trailing `/v1`, for others append `/v1` to a root path); reasoning levels `off/minimal/low/medium/high/xhigh/max`, defaulting to low, medium and high; explicitly declared interface values, with only `off` omittable; "a relay station inherits only levels commonly supported by models with the same ID whose interface values also match; aliases are not guessed"; `getModelLimits` priority (built-in limit table, then user configuration, then consistent values for the same name in the built-in catalog, falling back to 262144 and 32768) | The built-in model catalog implementation that depends on `@earendil-works/pi-ai` (replaced by self-maintained catalog data) |
| `apps/server/src/utils/ai/modelContextLimits.ts` | Model context and output limit table, matched by complete ID, normalized name and limited aliases, with specific model variants and dated versions taking priority | Matching rules and data | None |
| `apps/server/src/utils/ai/models.ts` | Fetch provider model lists | Headers and error handling | None |
| `apps/server/src/utils/ai/requestFiles.ts`, `billingUsage.ts` | In-request file (image) size control, usage | Image and request body size limit logic; usage fields (input, output, cache read, cache write); default budgets: 20 MiB of images per request and 32 MiB request body, overridable by provider configuration | Billing |
| `apps/server/src/utils/ai/files.ts` | File upload adaptation for text requests: DeepSeek only (source `https://api.deepseek.com`, paths empty, `/v1`, `/anthropic`, `/anthropic/v1`, all three protocols); uploaded images are referenced by file ID; uploads expire after 7 days, and the returned expiry must be later than one hour from now; 64 MiB per file, 200 MiB in total, 600 images; file IDs cached by content hash; when the provider responds 400/404/422 with a body stating the file expired, was deleted or does not exist, replace the invalid ID and retry once; upload requests carry `Connection: close`; DeepSeek does not accept video, so return an explanatory text | Adapter scope, limits, expiry and retry rules, cache key | The in-process pending-upload table; no Anthropic Files adapter is added |
| `apps/server/src/utils/ai/index.ts` (`portableTools`) | Tool argument processing before sending to the provider: strip `$defs` and `definitions` references, expanding them into a self-contained schema | Stripping rules | None |
| `apps/server/src/routes/ai/generate.ts` | Single text generation outside the agent: validate limits (2000 messages, 1000 content blocks per message, 32 tools, 100 KB tool argument JSON, 100 000 characters of system prompt, 32 references, 8 MB whole context), read workspace assets per `references`, then send | Limits and validation | Billing, SSE shell, multi-tenant routes |
| `apps/server/src/utils/media/billing.ts` | How price and balance are called: single-request deadlines of 8 seconds for price and 20 seconds for balance; price results capped at 500 entries with a 30-second cache (5 seconds for failures), `fresh` bypasses the cache; balances are stored per account as snapshots and merged on refresh | Deadlines and cache values | Billing |
| `apps/server/src/routes/providers/debug/*`, `utils/media/provider.ts` (`processMedia`) | Inspection and trial runs of TS source in the debug panel; the `processMedia` hook by which providers rewrite requests before submission | None | Nothing is migrated: both are tied to the TS source mechanism. Request preprocessing is done by each adapter inside its own `generate` |
| `apps/server/src/lib/modelReasoning.ts`, `mediaModelRequest.ts` | Reasoning level constants, media model request construction | Level constants | None |
| `packages/providers/types.d.ts`, `index.ts` | **Public interface of media providers** (TS type declarations): `ProviderDefinition` (`generateImage/Video/Audio`, `resumeTask`, `processMedia`, `getPrice`, `getBalance`), `ImageRequest`, `VideoRequest`, `AudioRequest`, `MediaInput` (`url`, `base64`, `binary`), `ProviderModel` (mode, size, ratio, duration and resolution mappings, voices, `rules` form rules), `ProviderTaskData` (persistable recovery data, which must not contain secrets or binaries), `ProviderPrice`, `ProviderPriceRequest` (reference assets pass metadata only), `ProviderBalance`; `getVideoRatios` (merge ratios by duration and resolution, defaulting to 16:9, 9:16, 1:1, 4:3, 3:4), `getQuoteTotal` (parse the displayed price as the total, clearly distinguishing "unit price" from "total price") | Request fields and semantics, mode enumerations, price parsing rules, recovery semantics (save recovery data immediately after acceptance; do not resubmit on recovery) | The mechanism by which providers are written as TS source and run in a VM; the `Bun` and `fluent-ffmpeg` tools in `this.tool` |
| `apps/server/src/utils/media/provider.ts` | Media provider file management: user-installed `.ts` source in the data directory `providers/`, loaded in a VM; model lists replaceable while functions are retained; keys in `settings.mediaProviderConfigs.<id>.apiKey`; strong warnings use the `terminal` source | Where provider configuration is stored and its fields (see data format); model list `mediaModelsSchema` (unique IDs, at most 2000, `type` is `text/image/video/audio`, unknown fields preserved) | **The entire "user TS source provider" mechanism** (for the replacement, see [provider migration](#provider-migration)) |
| `apps/server/src/utils/media/generation.ts`, `tasks.ts`, `schemas.ts` | Generation flow and tasks: checkpoint `MediaGenerationCheckpoint` (provider data, URL assets already obtained, count, files already written to disk with hashes); states `running/interrupted/succeeded/failed/cancelled`; `isMediaNotSubmitted` (counts as not submitted only when the host confirmed "the provider was not called"); reference media processed in order; only download addresses persisted, binaries written straight to disk; a failure rolls back only the files created by this run; `resume` does not resubmit; cancellation is idempotent | Checkpoint semantics, recovery, not-submitted determination, persistence and rollback rules | Billing (`billing.ts`, `chargeStatus`, `held`), multi-tenant identity |
| `apps/server/src/utils/media/priceReference.ts`, `billing.ts` | Reference asset metadata extraction, price and billing | Metadata required for price | Billing |
| `apps/server/src/routes/ai/`, `routes/providers/` (`media/*`, `models.ts`, `debug/*`) | Route shells: provider create/read/update/delete, model lists, debug runs | Business behavior: saves must carry `revision` for conflict detection; debug panel entry | Route shells |
| `packages/providerWeb/`, `packages/nodeShared/src/useNodeGeneration.ts`, `mediaModelJob.ts`, `useMediaPrice.ts` | Configuration interface data and node-side generation flows | Reference form rules and the trigger conditions for price reminders | Belongs to `ui` / `app` |

## Boundaries (what this module does not do)

- **No sessions or Agent loop**: message history, tool scheduling, compaction and sub-agents live in `agent`. This module only provides "send one request, get a stream".
- **No disk writes**: generated bytes are returned to the caller (`app` hands them to `workspace`). Task checkpoints are likewise handed to `app` as values to persist.
- **No interface**: configuration forms, price reminder copy and progress bars live in `ui`.
- **No billing**: accounts, gateways and billing are multi-tenant scope and are not migrated; only read-only provider capabilities such as "price and balance queries" are kept.
- **No provider scripts**: no JS runtime is embedded. Third-party provider adapters can only be built-in Rust adapters, declarative configuration, or Wasm plugins connected through the port.
- **No query caching**: price caches and balance snapshots are held by `app`; this module's `price` and `balance` make one real query each time.
- Does not depend on `agent` (conversely, `agent` may depend on this module).

## Allowed dependencies

Internal: `types`, `logging`. Third-party:

| Purpose | Choice | Notes |
|---|---|---|
| HTTP | `reqwest` (`rustls`, `stream`) | Consistent with `MIGRATION_PLAN.md` §3 |
| SSE | `eventsource-stream` | Per-event parsing with automatic reconnection disabled; the three protocols map directly to `TextEvent` |
| Templates and validation | `url`, `sha2`, `base64`, `regex`, `unicode-normalization` | Path and origin validation, template digests, media encoding, model limit rules |
| Media streams | `async-stream` | Compose checkpoint and polling steps |
| Serialization | `serde`, `serde_json` | |
| Async | `tokio`, `futures` | |
| Time | standard library `Duration` + `tokio::time` | Timeouts and polling backoff |

For dependency rules see [`../../migration/AGENTS.md`](../../migration/AGENTS.md).

## Design

### Three request paths

Generation adapters export parameter, role, type and capacity rules keyed by model, mode and catalog revision. The built-in adapters declare the complete schema for the first release; a built-in model without a declared schema is rejected before generation and quoting. [Semantic compilation](project-model.md#compile-by-context) emits neutral text fragments and slots; it reuses the video `ReferenceSlot` and `reference_order` and extends roles and other request slot orders as needed. The adapter renders slots as this protocol's placeholders/attachments and gives preview and submission the same rendering; unknown parameters are diagnosed before submission. Applicable project creative defaults and node overrides are both validated against the schema of the selected model and mode; a ratio, resolution, frame rate, language or combination that cannot be expressed reports a diagnostic before quoting and submission, located at the manifest key or node field that supplies the value. The `{{ref N}}` validation of existing concrete adapters applies only to their own rendering.

`ProviderRegistry::semantic_model_schema` returns only a schema the adapter declares through `MediaProviderPlugin::parameter_schema`; a model whose provider does not declare one is rejected with `providers.schema_unavailable`. `ProviderRegistry::model_schema` and `MediaClient::render_generation` resolve through the same strict lookup, so neither semantic rendering nor a direct request falls back to arbitrary parameters. Text models have no registry entry; `ModelParameterSchema::text` and `text_model_schema` build a declared text schema from the configured `ModelConfig`, including its `vision` capability, and `TextClient::model_schema` exposes it on the existing client. Text schemas declare `vision` and `doc-glossary`, reject unknown parameters, and only accept image inputs when vision is declared.

1. **Text**: `TextClient::stream(request, cancel)` returns an event stream. Events include text deltas, thinking deltas, tool call started, tool argument deltas, tool call finished, usage, finish reason, errors. The three protocols map to the same event type; tool argument fragments are assembled according to provider differences before the complete JSON is exposed.
2. **Media generation**: after `app` assigns a task ID, `MediaClient::generate` returns a `TaskEvent` stream. Synchronous providers return results directly; asynchronous providers submit, save the remote task identifier, poll and download. Checkpoints wait for confirmation through `TaskCheckpointSink`; recovery enters through `resume`.
3. **Query-style**: price, balance and text model lists are all one request plus a result, and are cancellable.

### Text protocol acceptance thresholds

| Protocol | Requests and model discovery | Streaming differences |
|---|---|---|
| OpenAI Chat Completions | `/chat/completions`, `/models` | Associate call IDs by choice and tool index; merge text, thinking and tool argument deltas; receive final usage after the finish reason. |
| OpenAI Responses | `/responses`, `/models` | Distinguish output item IDs from call IDs used to return tool results. Merge arguments per output item; complete argument events are used to verify existing fragments. |
| Anthropic Messages | `/v1/messages`, `/v1/models` | Associate call IDs by content block index and close blocks by start and stop events. Model lists support cursor pagination; missing or duplicate cursors are rejected. |

For protocol events, fields and request examples, see the provider documentation. [OpenAI Chat Completions](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create) · [OpenAI Responses stream events](https://developers.openai.com/api/reference/resources/responses/streaming-events) · [Anthropic Messages stream events](https://platform.claude.com/docs/en/build-with-claude/streaming) · [Anthropic model list](https://platform.claude.com/docs/en/api/models/list)

Path joining follows the legacy gateway prefix rules of `getProviderBaseUrl`. Model queries follow the legacy `fetchProviderModels` behavior: default authentication and custom headers, label and model limit mapping, deduplication, cancellation and a 30-second total timeout. Automatic redirects are disabled.

Each text request uses a single output selection. Buffer fragments of interleaved calls independently, and publish `ToolCallFinished` only for calls that have received the protocol completion boundary and can be parsed as a JSON object. Empty arguments must be explicitly represented as an empty object by the protocol. Calls without a call ID, conflicting completion content, unclosed calls, invalid JSON, or a broken stream missing the finish marker terminate with `BadResponse`. Normalize final usage before emitting a single `Finished`. Failures and cancellation end the stream with an error, preserving deltas already delivered. Signature or encrypted reasoning data that the protocol requires to be returned in later requests is handed to the caller verbatim as `ReasoningReplay`, associated with the corresponding thinking block, returned only to the original protocol and provider, and handled as session content. `providers` handles wire-protocol parsing of tool arguments; `agent` validates tool schemas and decides when to execute.

The three protocols are built directly on `reqwest` and `eventsource-stream`, ensuring that headers, address normalization, image budgets, thinking deltas, interleaved tool fragments, usage, finish reasons and cancellation are covered by the same set of tests. Fixtures are constructed from the official documentation and sanitized.

### Provider migration

| Source | Purpose |
|---|---|
| Built-in Rust adapters | Volcengine Ark `volcengine`: Seedream images and Seedance video, including endpoint overrides, asynchronous polling and cancellation. |
| Declarative templates | Cover simple media protocols with fixed HTTP operations and JSON field mappings. |
| Wasm plugins | Provide protocols that templates cannot express through `MediaProviderPlugin`. The Colab provider is adapted this way by `app` integrating `plugins`; this crate only defines the port and accepts it with a fake. |

Legacy `providers/*.ts` is inventoried only: `app` lists effective file names, provider IDs, file SHA-256 values and configuration keys present in `settings.mediaProviderConfigs.<id>`; it does not parse source, execute scripts, or read model lists or forms from source. Since there is no TS parser and a JS runtime is out of scope, models and forms in legacy TS cannot be reused; after the user picks a new adapter source (built-in, template or Wasm plugin) for each ID, the model list and form rules follow the new source, while credentials keep using `settings.mediaProviderConfigs.<id>.apiKey`. Legacy files are kept as is and are deleted by `app` only after the user confirms each file. Only one active adapter source is allowed per ID.

For a legacy checkpoint, published artifacts are checked first, and then an adapter with the same ID that declares support for the legacy format parses the recovery data: the adapter implements the optional method `legacy_task_data`, mapping legacy `providerData` to `ProviderTaskData`, returning `None` by default. Having the same name, or only preserving legacy configuration, is not enough evidence that recovery is possible. When the legacy version stored a checkpoint as `media<sha>.bin` (at most 140 MiB), `app` restores it into checkpoint JSON and published files before recovery and then hands it to `resume`; this module does not read legacy blobs.

### Declarative media templates

Version 1 is UTF-8 JSON. `app` reads and saves it, and passes bytes plus separate credentials through `ProviderRegistry::register_template`. Requests may be sent only after parsing and full validation succeed. The shape of a template document follows. Within `operations`, the same media type uses its lowercase type name.

| Field | Contract |
|---|---|
| `version`, `id`, `label`, `icon`, `readme`, `rules`, `models` | `version` is 1, and the ID matches the registration entry; `label` defaults to the ID. `icon`, `readme` and `rules` are interface metadata that `providers` hands to the host verbatim. Models follow the media model list, and IDs must be unique. |
| `baseUrl`, `headers`, `authentication`, `assetOrigins` | A fixed HTTP(S) base address; user information, query and fragment are forbidden. Custom headers are validated case-insensitively. Authentication supports no credentials, Bearer, or a fixed-name header; credentials are injected by the host, and a name collision between the auth header and a custom header rejects registration. `assetOrigins` additionally authorizes artifact origins; when not declared, only the same origin as the base address is allowed. |
| `operations` | Declares `generate` and optionally `price` for image, video and audio separately. There is at least one generation capability; balance uses the top-level optional `balance`, and one provider has only one query definition. |
| Request template | Generation submission is fixed to `POST`; other operations are fixed to `GET` or `POST`. Requests use fixed relative paths; `GET` may only have query parameters. Task query paths may contain a standalone `{remoteId}` segment, and the parameter is percent-encoded as a single segment. Query and JSON body field values are constants or JSON Pointers into supported request fields. Value types are preserved; a missing required field is an error. |
| Synchronous response mapping | Select an ordered asset array from the JSON response; map each item's URL and MIME type. |
| Asynchronous response mapping | Map the submission response to a non-empty remote task ID. The fixed `GET` polling configuration maps status, optional progress and final assets. Waiting, success and failure status values are all explicit and mutually exclusive. Unknown statuses and missing required fields are response errors. |
| Read-only response mapping | Price maps to `ProviderPrice`, balance to `ProviderBalance`. Asset references allow only the metadata required for pricing. |

The synchronous image template example uses a placeholder domain. The response `{"output":[{"url":"https://example.invalid/image.png","mime":"image/png"}]}` maps to one PNG artifact.

```json
{
  "version": 1,
  "id": "example",
  "baseUrl": "https://example.invalid/v1",
  "authentication": { "type": "bearer" },
  "models": [{ "id": "image-1", "label": "Image", "type": "image" }],
  "operations": {
    "image": {
      "generate": {
        "request": {
          "method": "POST",
          "path": "images",
          "json": {
            "model": { "from": "/model" },
            "prompt": { "from": "/prompt" }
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

Mapping values reference inputs with `{"from":"/field"}` or express constants with `{"const":value}`. Omissible inputs are marked `"optional":true` in the reference. Polling-type `generate.response` uses `"type":"async"`, `remoteId` and `poll`. Here `poll` contains `request`, `status`, `pending`, `succeeded`, `failed`, an optional `progress`, and the same asset selection fields. The three categories of the status mapping each use a mutually exclusive non-empty string array. Price and balance use the same `request` structure, and each `response` member maps a single JSON Pointer by the corresponding response field name. Relative request path joining preserves the base address prefix and rejects absolute paths, protocol-relative paths, and separators or dot segments that could change the path hierarchy after decoding. Artifact downloads accept only fixed HTTPS origins that are the same origin as the base address or declared in `assetOrigins` (loopback addresses may use HTTP), validating the normalized protocol, host and port on each use and rejecting user information and fragments. After import, the host confirms this origin; response content cannot add network authorization.

Version 1 limits field references to object keys and array indices of JSON Pointers; scripts, expressions, flow jumps and dynamic network destinations are not part of the template format. Submission, polling and read-only requests go only to the configured base address and do not follow redirects. Asset URLs are downloaded with a GET without provider authentication, obeying the same response size constraints and cancellation signals; downloads handle redirects per the rules in [Download](#download). Remote media URLs in inputs may be passed to the provider by mapping the original value. The template executor uses the shared media flow; polling may begin only after the remote task ID has been persisted, and timeouts and unknown statuses preserve the checkpoint. Template version 1 has no submission idempotency declaration, so a task with an unknown result is only queried or handed to the user for verification. After changing the template, target address or credentials, a checkpoint identity mismatch stops network recovery. Template cancellation only returns `NotCancellable`.

Version 1 is frozen with the capability boundaries below; protocols beyond the boundary are implemented as Wasm plugins:

| Capability | Version 1 |
|---|---|
| Submission method | A single JSON `POST`; multipart and two-step flows that upload a file and then reference it are unsupported |
| Authentication | No credentials, Bearer, or a fixed-name header; token refresh, signature computation or per-request dynamic authentication are unsupported |
| Request fields | Constants or JSON Pointer lookups; expressions, concatenation, conditionals and loops are unsupported |
| Polling | A single fixed `GET` with a three-category status mapping; multi-step polling and paginated results are unsupported |
| Idempotency | No submission idempotency declaration; tasks with unknown results are only queried or handed to the user for verification |
| Model list | Inline in the template; remote fetching is unsupported |

Incompatible new capabilities are provided as a new `version`, and the parsing rules of version 1 no longer change.

### Secrets

Secrets are held and passed in memory only as `logging::Secret` and are never written to logs; their location in settings is the same as the legacy version (`settings.json`), and writes go through `workspace`. Secrets and URL query parameters in error messages are sanitized before being returned (the legacy `errorMessage` does the same).

### Cancellation and timeouts

All requests carry a `CancellationToken`; cancellation aborts the local request and stops polling. A generation request already sent before cancellation may still be executing remotely. A definitive `Cancelled` result is reported only when it is known before sending that nothing was submitted, when the adapter confirms remote cancellation, or when the remote side has an explicit cancelled terminal state. Error bodies are read for at most 16 KiB and 3 seconds. Model list and media metadata responses are read up to 8 MiB; the download or decode limit for a single media item is the legacy 100 MiB. Polling starts at 1 second and caps at 30 seconds, including server-suggested retry delays. The deadlines for generate, readiness, task and download are declared by the adapter's `MediaTimeouts`; the task budget bounds asset-list refresh calls, and each poll `resume` call is bounded per request by the longer of the adapter's task and download budgets. A failed or timed-out poll is retried with backoff and reported with `providers.reconnecting`; polling ends an accepted task only on an explicit terminal provider result or cancellation. After acceptance, a local cancellation attempts remote cancellation once through the adapter cancel port with a new cancellation token and a 35-second bound so the plugin host's 30-second cancel deadline can produce its result; a confirmed remote cancellation ends the stream with `Cancelled`, while `NotCancellable`, an error, or the timeout ends it immediately with `ResultUnknown` carrying the known remote ID and preserves the accepted checkpoint. Polling never resumes after that cancellation attempt. A provider-reported cancelled poll result ends with `Cancelled` without another remote cancel call. Cancellation during asset download never calls remote cancel; it stops locally with `ResultUnknown` carrying the remote ID and keeps the checkpoint at `ResultsAvailable`. A Wasm 1.2.0 provider `resume` that stages a download through `host-http.send-staged` may use the catalog download budget as its call deadline, up to 5 minutes; a resume without a staged download keeps the 60-second cap, and 1.1.0 packages keep it in every case. The generate budget is the adapter's `generate` plus its `readiness`; the task budget defaults to 30 minutes, may reach 2 hours for a Wasm provider catalog, and is 45 minutes for Volcengine video. Polling has no cumulative wall-clock deadline, and each `resume` invocation starts a fresh poll stage.

Read-only requests retry at most twice on transient network errors, 429 or 5xx. Each operation has a total deadline: 30 seconds for model lists, 8 seconds for price and 20 seconds for balance, covering all retries and waits. The retry interval is the larger of `Retry-After` and the backoff, but a wait exceeding the remaining deadline does not happen; in that case the most recent error is returned directly, with the `RateLimited` suggested seconds passed through as is. Cancellation terminates a wait at any time.

### Download

Artifact addresses returned by adapters are downloaded uniformly by `MediaClient`; adapters do not download on their own.

- The download of each artifact (including redirects and retries) is limited by `MediaTimeouts.download`, and timeouts are handled per the rules below.
- At most 5 redirects are followed. The initial address must pass the adapter's origin validation; the redirect target must be HTTPS (loopback addresses may use HTTP), must not contain user information, and must not point to private, link-local or loopback addresses (except in test configurations where the initial address itself is loopback). The redirect target does not have to appear in `assetOrigins`, because CDN hops are decided by the origin server; after a cross-host hop, no provider authentication headers are sent.
- The size limit is 100 MiB; both a header-declared over-limit and an actual cumulative over-limit abort.
- The MIME type is determined by content magic bytes; only when detection fails is the response header used, then the adapter declaration. The result must belong to the requested media type, and the MIME must be in the extension whitelist: `image/png`, `image/jpeg`, `image/webp`, `image/gif`, `image/avif`, `image/bmp`, `image/tiff`, `video/mp4`, `video/webm`, `video/quicktime`, `video/ogg`, `audio/mpeg`, `audio/wav`, `audio/ogg`, `audio/webm`, `audio/flac`, `audio/aac`, `audio/mp4`, `audio/opus`, `audio/pcm`. Anything else returns `BadResponse`.
- A 401, 403, 404 or 410 response is treated as an expired signed address. When the checkpoint carries `provider_data`, `MediaClient` calls the adapter's recovery port to fetch the asset list again, replaces addresses by original index and saves them, then continues downloading; this refresh happens at most once per task, and a change in count after the refresh aborts. Synchronous results without a remote ID (such as Seedream) cannot be refreshed and return `ResultUnknown`, preserving the saved asset records.
- Other download failures (network, 5xx, timeout) return `ResultUnknown` after retries are exhausted, with the checkpoint staying at `ResultsAvailable`; the remote side has produced results, so they must not be reported as an ordinary failure. Items already downloaded and passing `verified_indices` are not downloaded again.

### Recovery

`MediaCheckpoint` is a versioned recovery record saved by the application. It preserves the provider data, artifact addresses, count, relative file paths and hashes from the legacy `MediaGenerationCheckpoint`, plus the submission stage and the expiry time of signed artifact addresses. Credentials, raw request or response bodies and binaries are not written to the checkpoint; signed URLs may be stored in the local task record but must not enter logs. Download addresses that cannot be safely persisted are fetched again by a supporting adapter.

1. Before loading a checkpoint, `app` confirms it holds the exclusive editing lease of the workspace the task belongs to, and acquires in-process execution rights by `TaskId`, covering both first submission and recovery until the in-flight request completes and the current state write finishes. The first checkpoint is created exclusively by global task ID; existing checkpoints use revision comparison, and conflicts are re-read first. The record to be submitted is persisted before sending; if saving fails, it is provable that nothing was submitted. On restart, a prepared record with no persisted evidence that it was not sent is treated as an unknown result.
2. Before acceptance, a timeout after sending, a dropped connection, a 5xx, or an unparseable confirmation response sets the task to `ResultUnknown`. Prefer persisting the remote task ID immediately after acceptance, then start polling. Once accepted, a dropped connection, failed poll, or per-request poll timeout is retried with backoff and does not end the task; explicit remote failures or cancellations are closed with their corresponding terminal states. After obtaining the final asset list, first save the result count, indices and persistable asset locations, then download. Cancellation or a timeout that only stops a local wait preserves the known result evidence.

    A checkpoint save failure has only three handling paths, distinguished by when the failure occurs:

   | Timing | Handling |
   |---|---|
   | Before sending (`Prepared`) | Return `NotSubmitted`; the request is not sent and retrying is safe |
   | After acceptance (`Accepted`) | Keep the remote ID in memory for this run, continue polling and downloading, and do not attempt remote cancellation; expose the persistence failure to the host through the progress code `providers.checkpoint_unsaved`, and still emit terminal events as usual |
   | Result list (`ResultsAvailable`) | Return `ResultUnknown` with the remote ID, and stop downloading |

    When the asset list contains both URLs and bytes, write `assets` to the checkpoint only if all entries are URLs; when any entry carries inline bytes, write no URL asset for that result set and download the byte results directly or hand them to the host for publication without putting them in the checkpoint. Staged results are written to `files` with their workspace-relative path, BLAKE3 hash and size before delivery. A `MediaClient` created with `with_inline_asset_delivery` calls `InlineAssetDelivery::stage` for every result that carries bytes or a staged file before the stream reports a terminal success. If staging fails, the task ends as `ResultUnknown` with the saved remote handle when one exists, and the request is never replayed to recover missing bytes. When the result-list checkpoint cannot be saved, the task ends as `ResultUnknown` with the saved remote handle when one exists; results are first staged through the hook when configured, so their bytes stay recoverable without replaying the request.

    Checkpoint fields are maintained by both sides, with the merge rules below:

   | Field | Writer | Merge |
   |---|---|---|
   | `version`, `provider_id`, `adapter_identity`, `connection_revision` | Written by `MediaClient` on first save | The host saves them as is, without rewriting |
   | `stage`, `provider_data`, `assets`, `asset_count` | `MediaClient` | `TaskCheckpointSink::save` replaces them wholesale with the passed values |
   | `files` | `MediaClient`, before delivery | A result snapshot (stage `ResultsAvailable` or a non-empty asset/file list) replaces the previous list wholesale, so stale staged entries cannot survive a refresh; an earlier `Prepared` or `Accepted` snapshot preserves the list |
   | `extra` | Both sides have their own keys | Merged by key; unknown keys are preserved
3. `app` verifies task ownership and the file identity, relative paths, sizes and hashes of published artifacts through the workspace. When the expected count is known and fully covers its indices, `app` reuses the artifacts directly. On partial success it passes verified indices, and `providers` returns only the missing items, preserving the original indices starting at 0. If the recovered result list changes count, has duplicate or out-of-range indices, it aborts, preserving all published files. When re-querying or refreshing download addresses, the adapter must preserve the artifact order of the same task.
4. Recovery checks `provider_id` first. When `adapter_identity` or `connection_revision` differs from the current values, recovery is still allowed: prefer the saved assets of the same task, then query or refresh assets with the known remote ID; an identity change only prohibits re-submission. A legacy checkpoint without `adapter_identity` is read as an empty value, and an empty value skips the identity comparison. When the remote ID is known but the query fails, expires or is rejected, that evidence is still preserved. When the stage is `Prepared` and no remote ID was ever obtained, the submission is not replayed; `resume` returns `ResultUnknown`, and the host can only guide the user to start a new operation; the remote identifier of a `ResultUnknown` is always preserved in the task record.

## Contracts

### Public interface

The public contract is defined by `crates/providers/src/contracts.rs`. The signatures and stable semantics that callers depend on are listed below; fields, defaults and builders follow that file.

```rust
pub struct TextClient;
impl TextClient {
    pub fn new(config: ProviderConfig, secret: Secret<String>) -> Result<Self, ProviderError>;
    pub async fn stream(&self, request: TextRequest, cancel: CancellationToken)
        -> Result<BoxStream<'static, Result<TextEvent, ProviderError>>, ProviderError>;
    pub async fn list_models(&self, cancel: CancellationToken)
        -> Result<Vec<DiscoveredModel>, ProviderError>;
    pub fn model_schema(&self, model: &str) -> Result<ModelParameterSchema, SchemaDiagnostic>;
}

pub struct ProviderConfig {
    pub id: String,
    pub label: String,
    pub api_url: Url,
    pub protocol: Protocol,
    pub headers: Vec<(String, String)>,
    pub models: Vec<ModelConfig>,
    pub max_request_bytes: Option<u64>,
    pub max_request_image_bytes: Option<u64>,
    pub extra: Map<String, Value>,
}
impl ProviderConfig {
    pub fn new(id: impl Into<String>, api_url: Url, protocol: Protocol) -> Self;
    pub fn with_label(self, label: impl Into<String>) -> Self;
    pub fn with_headers(self, headers: Vec<(String, String)>) -> Self;
    pub fn with_models(self, models: Vec<ModelConfig>) -> Self;
    pub fn with_request_limits(self, request_bytes: Option<u64>, image_bytes: Option<u64>) -> Self;
    pub fn validate(&self) -> Result<(), ProviderError>;
}

pub struct ModelConfig {
    pub id: String,
    pub label: String,
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub reasoning_efforts: ReasoningEfforts,
    pub extra: Map<String, Value>,
}
impl ModelConfig {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self;
    pub fn with_output_limits(self, context_window: Option<u64>, max_output_tokens: Option<u64>) -> Self;
    pub fn with_reasoning_efforts(self, reasoning_efforts: ReasoningEfforts) -> Self;
}

pub enum Protocol { OpenAiCompletions, OpenAiResponses, AnthropicMessages }
pub enum ThinkingLevel { Off, Minimal, Low, Medium, High, Xhigh, Max }
pub enum ReasoningEfforts { Inherit, Disabled, Explicit(BTreeMap<ThinkingLevel, Option<String>>) }

pub fn provider_config_from_value(value: &Value) -> Result<(ProviderConfig, Secret<String>), ProviderError>;
pub fn model_limits(provider_id: &str, model: &ModelConfig) -> ModelLimits;
pub fn model_reasoning(provider_id: &str, model: &ModelConfig, protocol: Protocol) -> ModelReasoning;
pub fn video_ratios(mappings: &[VideoRatioMapping], duration: Option<f64>, resolution: Option<&str>) -> Vec<String>;
pub fn quote_total(price: &str, details: &str) -> Option<f64>;

pub struct TextRequest {
    pub model: String,
    pub system: Option<String>,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolDefinition>,
    pub thinking: ThinkingLevel,
    pub max_output_tokens: Option<u64>,
}
impl TextRequest { pub fn new(model: impl Into<String>, messages: Vec<Message>) -> Self; }

pub enum TextEvent {
    TextDelta { block_id: String, text: String },
    ThinkingDelta { block_id: String, text: String },
    ReasoningReplay { block_id: String, data: ReasoningReplay },
    ToolCallStarted { block_id: String, call_id: String, name: String },
    ToolCallArguments { block_id: String, delta: String },
    ToolCallFinished { block_id: String, call_id: String, arguments: Value },
    Usage(TokenUsage),
    Finished { reason: FinishReason },
}

pub struct MediaInput {
    pub mime_type: String,
    pub name: Option<String>,
    pub source: MediaInputSource,
}
pub enum MediaInputSource { Url(Url), Base64(String), Bytes(Vec<u8>) }

pub enum MediaRequest { Image(ImageRequest), Video(VideoRequest), Audio(AudioRequest) }
pub enum MediaType { Image, Video, Audio }
pub struct GeneratedMedia {
    pub index: usize,
    pub kind: MediaType,
    pub source: MediaSource,
    pub mime_type: String,
    pub expires_at: Option<i64>,
}
pub enum MediaSource {
    Url(Url),
    Bytes(Vec<u8>),
    Staged { path: String, hash: String, size: u64 },
}

pub struct MediaSelection {
    pub provider_id: String,
    pub model: String,
    pub other: Map<String, Value>,
}

pub struct ImageRequest {
    pub selection: MediaSelection,
    pub prompt: String,
    pub negative_prompt: Option<String>,
    pub images: Vec<MediaInput>,
    pub mask: Option<MediaInput>,
    pub slots: Vec<InputSlot>,
    pub n: Option<u32>,
    pub ratio: Option<String>,
    pub size: Option<String>,
    pub quality: Option<String>,
    pub output_format: Option<String>,
}

pub struct VideoRequest {
    pub selection: MediaSelection,
    pub prompt: String,
    pub negative_prompt: Option<String>,
    pub mode: Option<VideoMode>,
    pub reference_order: Vec<ReferenceSlot>,
    pub images: Vec<MediaInput>,
    pub videos: Vec<MediaInput>,
    pub audios: Vec<MediaInput>,
    pub first_frame: Option<MediaInput>,
    pub last_frame: Option<MediaInput>,
    pub duration: Option<f64>,
    pub frame_rate: Option<f64>,
    pub ratio: Option<String>,
    pub resolution: Option<String>,
    pub generate_audio: Option<bool>,
    pub watermark: Option<bool>,
}

pub enum VideoMode { Named(String), References(Vec<ReferenceMode>) }
pub struct ReferenceMode { pub media_type: MediaType, pub count: u16 }
pub enum ReferenceSlot {
    Media { media_type: MediaType, index: usize },
    Role { role: ReferenceRole, media_type: MediaType, index: usize },
    FirstFrame,
    LastFrame,
    Text,
}

pub struct AudioRequest {
    pub selection: MediaSelection,
    pub text: Option<String>,
    pub prompt: Option<String>,
    pub audios: Vec<AudioReference>,
    pub images: Vec<MediaInput>,
    pub slots: Vec<InputSlot>,
    pub voice: Option<String>,
    pub speed: Option<f64>,
    pub volume: Option<f64>,
    pub pitch: Option<f64>,
    pub emotion: Option<String>,
    pub language: Option<String>,
    pub normalize_text: Option<bool>,
    pub format: Option<String>,
    pub sample_rate: Option<u32>,
    pub bitrate_kbps: Option<u32>,
}

pub struct AudioReference { pub input: MediaInput, pub text: Option<String> }

pub struct PriceReference {
    pub mime_type: String,
    pub size_bytes: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration: Option<f64>,
    pub frame_rate: Option<f64>,
}

pub struct PriceRequest {
    pub provider_id: String,
    pub model: String,
    pub kind: Option<MediaType>,
    pub parameters: Map<String, Value>,
    pub references: BTreeMap<String, Vec<PriceReference>>,
}

pub struct ProviderPrice { pub price: String, pub tips: String, pub total_amount: Option<f64> }
pub enum KeyBalance { Unavailable, Unlimited, Limited(f64) }
pub struct ProviderBalance {
    pub balance: f64,
    pub unit: String,
    pub key_balance: KeyBalance,
    pub total_consumption: Option<f64>,
    pub total_recharge: Option<f64>,
}
impl ProviderBalance {
    pub fn new(balance: f64, unit: impl Into<String>, key_balance: KeyBalance) -> Self;
}

pub struct MediaProviderConfig {
    pub id: String,
    pub connection_revision: String,
    pub settings: Map<String, Value>,
}

pub enum ProviderModelType { Text, Image, Video, Audio }
pub struct DiscoveredModel {
    pub id: String,
    pub label: String,
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u64>,
}
pub struct MediaTimeouts { pub submit: Duration, pub generate: Duration, pub readiness: Duration, pub task: Duration, pub download: Duration }

pub struct TokenUsage { pub input: u64, pub output: u64, pub cache_read: u64, pub cache_write: u64 }
pub enum FinishReason { Stop, ToolCalls, Length, ContentFilter, Other(String) }
pub struct Message { pub role: MessageRole, pub blocks: Vec<MessageBlock> }
pub enum MessageRole { User, Assistant, Tool }
pub enum MessageBlock {
    Text(String),
    Image { input: MediaInput },
    Thinking { text: String, replay: Option<ReasoningReplay> },
    ToolCall { id: String, name: String, arguments: Value },
    ToolResult { id: String, text: String, images: Vec<MediaInput>, failed: bool },
    Video { input: MediaInput },
    Document { input: MediaInput },
}
pub struct ReasoningReplay { pub provider_id: String, pub protocol: Protocol, pub data: Value }
pub struct ToolDefinition { pub name: String, pub description: String, pub parameters: Value }
```

`MessageBlock` is `#[non_exhaustive]`; external crates create blocks through the `text`, `image`, `video`, `document`, `thinking`, `tool_call` and `tool_result` constructors; the `mime_type` of `Video` and `Document` must belong to the corresponding category, and a provider whose protocol does not support the category returns `Unsupported` before sending; block-ending events are finalized uniformly by the caller before `Finished`.

```rust

pub struct MediaClient;
impl MediaClient {
    pub fn new(registry: ProviderRegistry, checkpoints: Arc<dyn TaskCheckpointSink>) -> Result<Self, ProviderError>;
    pub fn with_inline_asset_delivery(self, delivery: Arc<dyn InlineAssetDelivery>) -> Self;
    pub fn generate(&self, task_id: TaskId, request: MediaRequest, cancel: CancellationToken)
        -> BoxStream<'static, TaskEvent<Vec<GeneratedMedia>>>;
    pub fn resume(&self, task_id: TaskId, checkpoint: MediaCheckpoint, verified_indices: BTreeSet<usize>, cancel: CancellationToken)
        -> BoxStream<'static, TaskEvent<Vec<GeneratedMedia>>>;
    pub async fn price(&self, request: PriceRequest, cancel: CancellationToken) -> Result<Option<ProviderPrice>, ProviderError>;
    pub async fn balance(&self, provider_id: &str, cancel: CancellationToken) -> Result<ProviderBalance, ProviderError>;
    pub fn model_schema(&self, provider_id: &str, model: &str) -> Result<ModelParameterSchema, SchemaDiagnostic>;
    pub fn semantic_model_schema(&self, provider_id: &str, model: &str) -> Result<ModelParameterSchema, SchemaDiagnostic>;
    pub fn render_generation(&self, selection: MediaSelection, neutral: NeutralRequest)
        -> Result<RenderedGeneration, RenderFailure>;
}

pub trait InlineAssetDelivery: Send + Sync {
    fn stage<'a>(&'a self, task_id: &'a TaskId, assets: &'a [GeneratedMedia])
        -> BoxFuture<'a, Result<(), ProviderError>>;
}

pub struct ProviderRegistry;
impl ProviderRegistry {
    pub fn new() -> Self;
    pub fn register_builtin(&mut self, config: MediaProviderConfig, secret: Secret<String>) -> Result<(), ProviderError>;
    pub fn register_template(&mut self, config: MediaProviderConfig, document: &[u8], secret: Secret<String>) -> Result<(), ProviderError>;
    pub fn register_plugin(&mut self, config: MediaProviderConfig, plugin: Arc<dyn MediaProviderPlugin>) -> Result<(), ProviderError>;
    pub fn list_providers(&self) -> Vec<ProviderDescriptor>;
    pub fn model_schema(&self, provider_id: &str, model: &str) -> Result<ModelParameterSchema, SchemaDiagnostic>;
    pub fn semantic_model_schema(&self, provider_id: &str, model: &str) -> Result<ModelParameterSchema, SchemaDiagnostic>;
}

pub struct ProviderDescriptor {
    pub id: String,
    pub label: String,
    pub icon: Option<String>,
    pub readme: Option<String>,
    pub version: String,
    pub models: Vec<ProviderModel>,
    pub rules: Vec<Value>,
    pub supports_price: bool,
    pub supports_balance: bool,
    pub requires_secret: bool,
    pub timeouts: MediaTimeouts,
}

pub struct ProviderModel {
    pub id: String,
    pub label: String,
    pub model_type: ProviderModelType,
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub extra: Map<String, Value>,
}

pub struct ProviderTaskData { pub remote_id: Option<String>, pub extra: Map<String, Value> }
pub enum SubmissionStage { Prepared, Accepted, ResultsAvailable }
pub struct CheckpointAsset {
    pub index: usize,
    pub url: Url,
    pub mime_type: String,
    pub media_type: Option<MediaType>,
    pub expires_at: Option<i64>,
    pub extra: Map<String, Value>,
}
pub struct CheckpointFile {
    pub index: usize,
    pub path: String,
    pub bytes: u64,
    pub hash: String,
    pub mime_type: String,
    pub media_type: Option<MediaType>,
    pub extra: Map<String, Value>,
}

pub struct MediaCheckpoint {
    pub version: u32,
    pub provider_id: String,
    pub adapter_identity: String,
    pub connection_revision: String,
    pub stage: Option<SubmissionStage>,
    pub provider_data: Option<ProviderTaskData>,
    pub assets: Vec<CheckpointAsset>,
    pub asset_count: Option<usize>,
    pub files: Vec<CheckpointFile>,
    pub extra: Map<String, Value>,
}
impl MediaCheckpoint { pub fn effective_stage(&self) -> SubmissionStage; }

pub enum MediaSubmission { Complete(Vec<GeneratedMedia>), Accepted(ProviderTaskData) }
pub enum MediaPoll { Pending(Option<f32>), Complete(Vec<GeneratedMedia>), Failed(ProviderError), Cancelled }
pub enum MediaCancel { Confirmed, NotCancellable }
```

```rust
pub enum ReferenceRole {
    FirstFrame, LastFrame, ReferenceImage, StyleReference, InpaintMask, ControlDepth,
    ControlPose, ReferenceVideo, VoiceReference, AudioReference, BackgroundAudio,
    LipSyncAudio, SystemContext, Attachment,
}
pub enum InputSlot { Media { role: ReferenceRole, media_type: MediaType, index: usize }, Mask }
pub enum CreativeField { AspectRatio, Resolution, FramesPerSecond, Language }
pub enum ParameterValueType {
    Integer { minimum: Option<i64>, maximum: Option<i64> },
    Number { minimum: Option<f64>, maximum: Option<f64> },
    Boolean,
    Text { maximum_characters: Option<usize> },
    Enumeration { values: Vec<Value> },
}
pub struct ParameterSpec {
    pub key: String,
    pub label: Option<String>,
    pub value_type: ParameterValueType,
    pub default: Option<Value>,
    pub required: bool,
    pub creative: Option<CreativeField>,
    pub value_map: BTreeMap<String, String>,
}
pub struct InputRoleSpec {
    pub role: ReferenceRole,
    pub media_type: Option<MediaType>,
    pub minimum: u16,
    pub maximum: u16,
}
pub struct ModelParameterSchema {
    pub provider_id: String,
    pub model: String,
    pub family: String,
    pub media_type: Option<MediaType>,
    pub supports_vision: bool,
    pub parameters: Vec<ParameterSpec>,
    pub input_roles: Vec<InputRoleSpec>,
    pub supports_negative_prompt: bool,
    pub requires_prompt: bool,
    pub allow_unknown_parameters: bool,
}
impl ModelParameterSchema {
    pub fn new(provider_id: impl Into<String>, model: impl Into<String>, family: impl Into<String>, media_type: MediaType) -> Self;
    pub fn text(provider_id: impl Into<String>, model: impl Into<String>, family: impl Into<String>) -> Self;
    pub fn is_text(&self) -> bool;
    pub fn with_vision(self) -> Self;
    pub fn parameter(&self, key: &str) -> Option<&ParameterSpec>;
    pub fn input_role(&self, role: ReferenceRole) -> Option<&InputRoleSpec>;
    pub fn resolve(&self, creative: &CreativeValues, overrides: &Map<String, Value>) -> ResolvedParameters;
    pub fn validate_generation_request(&self, request: &MediaRequest) -> Vec<SchemaDiagnostic>;
}
pub fn text_model_schema(provider_id: &str, model: &ModelConfig) -> ModelParameterSchema;
pub struct CreativeValues {
    pub aspect_ratio: Option<String>,
    pub resolution: Option<String>,
    pub frames_per_second: Option<u32>,
    pub language: Option<String>,
}
pub struct SchemaDiagnostic {
    pub code: SchemaDiagnosticCode,
    pub parameter: String,
    pub location: String,
    pub label: Option<String>,
    pub value: Option<String>,
    pub allowed_values: Vec<String>,
    pub minimum: Option<String>,
    pub maximum: Option<String>,
}
pub enum ParameterOrigin { SchemaDefault, CreativeDefault, ExplicitOverride }
pub struct ResolvedParameters {
    pub values: Map<String, Value>,
    pub origins: BTreeMap<String, ParameterOrigin>,
    pub diagnostics: Vec<SchemaDiagnostic>,
}
pub struct PromptAttachment { pub role: ReferenceRole, pub input: MediaInput }
pub enum PromptPart {
    Text(String),
    Media { role: ReferenceRole, input: MediaInput },
    Slot { index: usize },
}
pub struct NeutralRequest {
    pub parts: Vec<PromptPart>,
    pub attachments: Vec<PromptAttachment>,
    pub negative_prompt: Option<String>,
    pub creative: CreativeValues,
    pub overrides: Map<String, Value>,
}
pub struct LoweredSlot {
    pub attachment: usize,
    pub role: ReferenceRole,
    pub media_type: Option<MediaType>,
    pub index: usize,
    pub mask: bool,
    pub occurrences: usize,
    pub reference_position: Option<usize>,
}
pub struct LoweredGeneration {
    pub prompt: String,
    pub negative_prompt: Option<String>,
    pub parameters: Map<String, Value>,
    pub origins: BTreeMap<String, ParameterOrigin>,
    pub slots: Vec<LoweredSlot>,
}
pub fn lower_generation(schema: &ModelParameterSchema, neutral: &NeutralRequest)
    -> Result<LoweredGeneration, RenderFailure>;
pub struct RenderedGeneration { pub request: MediaRequest, pub parameters: Map<String, Value> }
pub struct RenderFailure { pub diagnostics: Vec<SchemaDiagnostic> }
pub fn render_generation(schema: &ModelParameterSchema, selection: MediaSelection, neutral: NeutralRequest)
    -> Result<RenderedGeneration, RenderFailure>;
```

`ModelParameterSchema::resolve` applies schema defaults, then project creative values, then node overrides; a later layer wins. `origins` records which of those three layers supplied each accepted value. A creative value passes through the parameter's `value_map` and then the declared value type, so a model tier such as `1080p` can resolve to a model parameter value such as `1.5K`. Required parameters are checked after all layers. A diagnostic points at `schema.default.<key>`, `creative_defaults.<key>` or `params.<key>` according to the layer that supplied the rejected value. `lower_generation` runs the same resolution, prompt concatenation, slot validation and combination checks as `render_generation` but returns the prompt, parameters, origins and slot metadata without building a `MediaRequest`, so a quote and a preview can run before materialization. `render_generation` is the single neutral rendering step for preview and submission: it joins text fragments, binds attachments to slot roles in encounter order, renders the effective parameters into the request, and returns every diagnostic instead of submitting. `NeutralRequest::attachments` is the indexed attachment list; `PromptPart::Slot(index)` marks an inline occurrence of one attachment, and the same index may occur more than once. `PromptPart::Media` attachments join the effective list after the declared attachments, in part order. For video, each slot occurrence renders a `{{ref N}}` marker whose `N` is the attachment's position in `reference_order`, so duplicate occurrences share one attachment and one reference while both markers remain in the prompt. `PromptPart::Media` keeps the earlier encounter-ordered form for existing callers and adds no marker. `InputSlot` preserves the role and source index of every image or audio input so an adapter with a dedicated style, mask or voice slot can tell them apart. Video slots use `ReferenceSlot::Role` for style, attachment, voice, background and lip-sync media, and the plain `ReferenceSlot::Media` form for reference images, reference videos and ordinary audio. `validate_generation_request` applies the same parameter, requiredness, negative-prompt and slot checks to a request that a caller assembled without rendering; `MediaClient::generate` and `MediaClient::price` reject undeclared models and requests that fail validation.

Schema diagnostics carry bounded presentation detail from their schema (`label`, `value`, `allowed_values`, and numeric or character bounds) and are not persisted. A text schema has `media_type == None` and `is_text()` returns true, and it carries `supports_vision`. `text_model_schema` reads the configured model's `vision` (or `supportsVision`) capability; without it, `vision` accepts only `false` and image inputs are rejected, while `doc-glossary` remains available. `render_generation` rejects a text schema with `providers.unsupported_request`; text generation uses `lower_generation` plus `TextClient::stream`.

| Stable code under `providers.` | Condition |
|---|---|
| `parameter_unknown`, `parameter_invalid`, `parameter_missing`, `parameter_combination` | An override names an undeclared parameter, a value fails its type or range, a required parameter is absent, or the combination of slots and mode is invalid |
| `parameter_invalid_default` | A schema default fails its own type or range |
| `schema_unavailable` | The selected model is not declared by its provider |
| `slot_unavailable`, `slot_count`, `slot_media_type` | A slot role is not accepted by the model, exceeds its capacity, or receives the wrong media type |
| `negative_prompt_unsupported` | The request carries a negative prompt and the model declares no support |
| `unsupported_request` | The schema does not describe a media request, such as a text schema passed to `render_generation` |

- `TextRequest::new` takes the selected model ID and messages; the system prompt, tools, thinking level and output limit are supplied by builders. `TextClient::new` validates the configuration, and `stream` validates the model, tools, messages and budgets before sending.
- `ToolCallStarted` provides both the protocol block ID and the call ID. The block ID only associates deltas within the same stream; the call ID is used to return tool results. For OpenAI Responses the two correspond to the output item ID and the `call_id` respectively; other protocols may use the same value.
- The `mime_type` of `MediaInput` is the required media type; `name` is only used for display or upload naming. `Bytes` is passed in-process only, and templates encode size-checked bytes as Base64.
- `ProviderConfig.label` and `ModelConfig.extra` preserve display names and unknown fields from legacy settings; custom headers may contain credentials and must not be written to logs.
- `MediaCheckpoint` is persisted in camelCase; legacy records without `version` infer the stage from `effective_stage`. `CheckpointAsset` may store a signed URL with an expiry, but must not contain provider credentials.
- The streams returned by `MediaClient::generate` and `resume` start with `Started` and end with a unique terminal state; the artifacts of `Succeeded` have already been downloaded as bytes, and `Url` exists only inside checkpoints and adapters.
- `ProviderDescriptor.rules`, `icon` and `readme` are supplied by the adapter to the interface; `providers` does not interpret form rules. Update checks are outside this module; adapter updates ship with the application or the plugin. The `rules` of built-in adapters contain only localization keys (rule titles use `titleKey`, validation messages use `messageKey`, and key names are prefixed with the provider ID) and no natural-language copy; `ui` resolves them by key; `rules` provided by templates and plugins stay opaque and are handed to the interface as is, without host localization.
- `MediaTimeouts` declares the submit, generate, readiness, task and download limits per adapter; the generate budget is `generate + readiness`, the task budget defaults to 30 minutes, up to 2 hours for a Wasm provider catalog, and each poll `resume` call uses the longer of the task and download budgets as its per-request timeout. A 1.2.0 Wasm catalog may declare `generateMs` up to 20 minutes and `readinessMs` up to 60 minutes; the host runs those generate calls in a separate two-slot pool.

### Required ports

```rust
pub trait MediaProviderPlugin: Send + Sync {
    fn descriptor(&self) -> ProviderDescriptor;
    fn parameter_schema(&self, model_id: &str) -> Option<ModelParameterSchema>;
    fn adapter_identity(&self) -> &str;
    fn generate(&self, request: MediaRequest, context: PluginContext)
        -> BoxFuture<'_, Result<MediaSubmission, ProviderError>>;
    fn resume(&self, data: ProviderTaskData, context: PluginContext)
        -> BoxFuture<'_, Result<MediaPoll, ProviderError>>;
    fn cancel(&self, data: ProviderTaskData, context: PluginContext)
        -> BoxFuture<'_, Result<MediaCancel, ProviderError>>;
    fn price(&self, request: PriceRequest, context: PluginContext)
        -> BoxFuture<'_, Result<Option<ProviderPrice>, ProviderError>>;
    fn balance(&self, context: PluginContext)
        -> BoxFuture<'_, Result<ProviderBalance, ProviderError>>;
    fn legacy_task_data(&self, data: &Map<String, Value>) -> Option<ProviderTaskData> { None }
}

pub struct PluginContext { pub task_id: Option<TaskId>, pub cancel: CancellationToken }

pub trait FileCache: Send + Sync {
    fn get<'a>(&'a self, key: &'a FileCacheKey) -> BoxFuture<'a, Option<CachedFile>>;
    fn put<'a>(&'a self, key: &'a FileCacheKey, file: CachedFile) -> BoxFuture<'a, ()>;
    fn remove<'a>(&'a self, key: &'a FileCacheKey) -> BoxFuture<'a, ()>;
}
pub struct FileCacheKey { pub provider_id: String, pub content_sha256: String }
pub struct CachedFile { pub file_id: String, pub expires_at: i64 }

pub struct TextRequestLimits {
    pub messages: usize,
    pub blocks_per_message: usize,
    pub tools: usize,
    pub tool_parameters_bytes: usize,
    pub system_characters: usize,
    pub total_bytes: u64,
}
impl TextRequestLimits { pub fn node_generation() -> Self; }
impl TextRequest { pub fn validate_limits(&self, limits: &TextRequestLimits) -> Result<(), ProviderError>; }
impl TextClient { pub fn with_file_cache(self, cache: Arc<dyn FileCache>) -> Self; }

pub trait TaskCheckpointSink: Send + Sync {
    fn save<'a>(&'a self, task_id: &'a TaskId, checkpoint: &'a MediaCheckpoint)
        -> BoxFuture<'a, Result<(), ProviderError>>;
}
```

- `MediaProviderPlugin` is implemented by built-in adapters, declarative templates and Wasm components adapted by `app`. The generation port submits once and returns a result or a remote ID; the recovery port only queries tasks that have been accepted. Before the generation or recovery port returns `Cancelled`, it must confirm that the remote side has cancelled, or that the submission never left this machine; otherwise it returns `ResultUnknown`. A Wasm 1.2.0 adapter may return a deferred submission while it waits for the remote client or model to become ready: that promise means nothing was submitted, and the `app` adapter retries `generate` with the same request inside the declared readiness budget. `providers` never sees the deferred variant, so it never replays a checkpointed submission.
- `adapter_identity` identifies the adapter definition: built-in Rust uses the version, templates use the SHA-256 of the definition content, and Wasm uses the plugin version and component hash. `connection_revision` is saved by the host in `MediaProviderConfig` and represents the provider address, account and credential configuration; it is independent of `adapter_identity`, and neither may be derived from the other at registration. Both are used as checkpoint identity records and as guards against re-submission: re-submission is prohibited when identities differ, but recovery with saved assets or a remote ID is not blocked.
- A plugin instance binds its own configuration and secrets at construction; `register_plugin` registers only the already bound instance and its `MediaProviderConfig`, and the registry offers only registration with configuration. After settings change, `app` rebuilds instances and constructs a new registry.
- `legacy_task_data` returns `None` by default; when an adapter declares support for the legacy `MediaGenerationCheckpoint.providerData`, it returns the mapped result. An empty `ProviderTaskData.remote_id` means the adapter has no remote task identifier (for example, a synchronous result), in which case recovery can only rely on saved `assets`.
- `TaskCheckpointSink` is implemented by `app`, writes through `workspace` and merges artifact records serially per task; for merge rules see [Recovery](#recovery). The three handling paths for save failures are in the same section's table: before sending return `NotSubmitted`; after acceptance keep the remote ID in memory and continue; a result-list save failure returns `ResultUnknown`.
- `ProviderRegistry` validates registrations by ID; a conflict returns `InvalidConfig`. An ID absent from the built-in list returns `Unsupported`. After registration, `MediaClient` holds an immutable registry; a settings change constructs a new client, and in-flight tasks keep their original adapter identity.
- `resume` uses only the remote ID in the checkpoint, re-downloadable artifact addresses or verified indices, and does not replay the submission. `verified_indices` comes from the host's current verification results; when the set is non-empty, validate the count and index bounds, and do not return indices that already passed. When it is empty, recovering a task that has not yet obtained a result list is allowed.
- The checkpoint `files` are written by `MediaClient` from staged adapter results and verified again by the host when it copies them; this module only uses the explicitly passed `verified_indices` to skip verified items. Adapters provide remote URLs, inline bytes or host-staged files.
- `TaskEvent::Started` means the local flow has begun; submission, polling and download report progress with `providers.submitting`, `providers.polling` and `providers.downloading` respectively, a failed poll reports `providers.reconnecting` while it retries with backoff, and a checkpoint save failure after acceptance is reported with `providers.checkpoint_unsaved`. Each call emits only one terminal state. When the remote side has not confirmed termination, use `ResultUnknown`.
- The `reference_order` of a video request is passed only to adapters that declare support for reference order in their descriptor; when passed, validate that each slot points to an existing asset and that every `{{ref N}}` in the prompt has a corresponding slot (`reference_order[0]` corresponds to `{{ref 1}}`). Request limits: 100 000 characters of prompt, 64 images, videos and audios each, duration at most 3600 seconds, `reference_order` at most 256 entries, `ReferenceMode.count` from 1 to 256, provider ID matching `^[a-z][a-zA-Z0-9]{0,95}$`, and model ID at most 256 characters.
- Default text request budgets: 20 MiB of images per request and 32 MiB request body, overridable by the two limits in `ProviderConfig`. `FileCache` is implemented by `app` and persisted to the application data directory; `TextClient` can still upload when no cache is set, it just does not reuse. The scope, limits and retries of DeepSeek file uploads are described in [master reference](#master-reference); the call order is: check the cache, upload, replace file references in the request; when the provider states the file is invalid, remove the cache entry, upload again and retry once, and return the provider error if it still fails.
- Before a text request is sent, strip `$defs` and `definitions` references from the tool argument schema. `TextRequestLimits::node_generation()` gives the limits of the master single text generation path (2000 messages, 1000 content blocks per message, 32 tools, 100 KB per tool argument, 100 000 characters of system prompt, 8 MB whole request), validated explicitly by callers that use that path; `agent` session requests do not apply them.

### Events and errors

`ProviderError` (`#[non_exhaustive]`, stable codes):

| Variant | Stable code | Meaning |
|---|---|---|
| `InvalidConfig` | `providers.invalid_config` | Invalid address, headers, protocol or model configuration |
| `Unauthorized` | `providers.unauthorized` | Invalid key or insufficient permission (401, 403) |
| `RateLimited` | `providers.rate_limited` | Rate limited, with suggested retry seconds |
| `InsufficientBalance` | `providers.insufficient_balance` | Insufficient quota (402 etc.) |
| `Network` | `providers.network` | Connection failure, timeout |
| `Server` | `providers.server_error` | 5xx for read-only or text operations. A 5xx during media submission is classified as `ResultUnknown` |
| `BadResponse` | `providers.bad_response` | The response cannot be parsed |
| `Unsupported` | `providers.unsupported` | The model or mode is unsupported, for example no video generation capability |
| `RequestTooLarge` | `providers.request_too_large` | Over the request budget. Carries `budget` (one of request body, total images, file upload or upstream 413), the budget limit, the actual byte count (unknown for upstream 413) and the index of the image that exceeded the limit, so the interface can prompt which part to reduce |
| `NotSubmitted` | `providers.not_submitted` | The host confirmed the provider was not called (retrying is safe) |
| `ResultUnknown` | `providers.result_unknown` | The request may have been accepted, with a safe recovery identifier (such as a known remote task ID). The interface offers an entry point to verify or continue recovery |
| `TaskFailed` | `providers.task_failed` | The provider gave an explicit failed terminal state |
| `Cancelled` | `providers.cancelled` | Cancelled |
| `ConversionUnavailable` | `providers.audio_conversion_unavailable` | The provider asked for MP3 but the configured FFmpeg or its `libmp3lame` encoder is unavailable. Carries the tool name; never falls back to WAV |

`RequestTooLarge` is a `#[non_exhaustive]` struct variant; added fields are incremental changes. An upstream 413 maps to it rather than to `BadResponse`. Retry eligibility is determined by the operation stage and provider capabilities together. Credentials and URL query parameters are sanitized before errors enter logs.

### Data format

- **Text providers**: `settings.customProviders[]` in `settings.json`, with fields as in the master reference; unknown fields are preserved; `apiKey` is stored in plaintext (following the legacy format; whether to migrate to the system keychain is an open question).
- **Media provider configuration**: `settings.mediaProviderConfigs.<id>` (including `apiKey` and provider rule fields).
- **Media provider source** (legacy `<data directory>/providers/*.ts`): inventoried only (file name, provider ID, SHA-256, configuration keys), with the original files preserved; see [provider migration](#provider-migration).
- **Task checkpoints**: project-scoped and bound to provider identity, persisted in camelCase, with field names matching the legacy `MediaGenerationCheckpoint` and unknown fields preserved. New writes use `version: 1`; records without `version` are read as the legacy format, and `effective_stage` infers the stage from `providerData`, `assets` and `files`. Legacy `files` missing `bytes` are read as 0, and legacy `assets` missing an index are filled in array order; versions above 1 are refused for recovery; legacy records without `adapterIdentity` are read as an empty value. A missing `remote_id` is valid. Signed artifact URLs may be stored in the task record with `expiresAt`; credentials, request bodies and binaries are not written to the checkpoint. A legacy in-flight task that cannot be parsed, has no verifiable artifacts and has no remote identifier enters result-unknown. Legacy project task records do not enter project loading.
- **Declarative templates**: read and saved by `app` through the workspace. For the compatible format and validation rules see [declarative media templates](#declarative-media-templates). Templates may declare `label`, `icon`, `readme`, `rules` and `assetOrigins`; `rules` is opaque JSON to `providers`.
- Model list `models[]`: `id`, `label`, `type` (`text/image/video/audio`), `rules`, `imageSizes`, `imageRatios`, `durationResolutionMap`, `voices`, and all other unknown fields are preserved; IDs are unique, at most 2000. Media requests accept only `image/video/audio` models; `text` entries stay in the list but do not participate in media routing.

### Concurrency and threading

Everything is `async` and runs on the `tokio` runtime; callers do not wait on the UI thread. `TextClient` and `MediaClient` are cloneable (sharing a connection pool internally). `app` consumes streams continuously in the background and registers terminal states; dropping an interface subscription does not change the task lifecycle. Cancellation uses a token and waits for a verifiable result. Media task concurrency is controlled by the caller; this module imposes no global limit on concurrent requests to the same provider, but honors rate-limit responses.

### Stability

All public data structures crossing crate boundaries are `#[non_exhaustive]`; new events, errors, media fields and providers are incremental changes. Removing fields or changing stable error codes is a breaking change.

## Requirements for other modules

- `agent` consumes `TextClient`, `TextRequest`, `TextEvent` and related text types; media capabilities are delivered through `app`'s tool port.
- `app` assigns task IDs, persists checkpoints and terminal states, and saves generated results through `workspace` with hash verification. A streaming success from the provider only means the result has been obtained. `app` registers a task as successful only after the workspace publication succeeds. After a publication failure, recover from existing artifacts or the remote task, leaving the original submission unchanged.
- `app` holds the price cache (at most 500 entries, 30 seconds, 5 seconds for failures, `fresh` bypasses it) and balance snapshots; `price` and `balance` do not cache. `app` implements `FileCache`, checkpoint merging (`files` follow the stored value), restoration of legacy `media<sha>.bin`, and the legacy TS provider inventory, and still hands the checkpoint to `resume` when the identity or connection revision changes.
- Corresponding changes to connectors, plugins and the log vocabulary are described in their own documents: the Wasm adaptation of `plugins` must adjust to `remote_id: Option<String>`, `legacy_task_data` and per-instance configuration binding; the `logging` vocabulary must include `providers.checkpoint_unsaved` and `providers.media_poll_retrying`; the stage codes of `types`' `TaskProgress` follow the existing structure and need no change.
- Text requests log provider, model and protocol at `debug`; media logs start, polling, poll retries, checkpoint failures, cancellation and terminal states with `task_id`. Unknown results and checkpoint failures are logged at `warn`, and credentials, prompts, replies or file contents are not recorded.
- First-event latency, media download peak memory and cancellation drain time are listed in manual acceptance. The interface localizes through stable codes.

## Acceptance and testing

The acceptance items follow. Run `cargo test -p providers`; all HTTP uses a local `wiremock`, and no real provider is accessed. The cases below are implementation acceptance targets.

- **Text streams**: sanitized SSE replays for the three protocols constructed from the official documentation; cover text, thinking deltas, interleaved tool fragment assembly, parallel tool calls, usage statistics, finish reasons and broken-stream errors.
- **Reasoning levels**: `model_reasoning` against the master cases: unknown models default to low, medium and high, an explicit `false` disables, explicit interface values, relay stations take the intersection with consistent interface values; the compatibility switch for explicit Anthropic effort.
- **Model limits**: the priority and fallback values of `model_limits`.
- **Headers and addresses**: invalid headers, case-insensitive duplicates, base address normalization, image and request body budgets, cancellation.
- **Cancellation and timeouts**: a pre-cancelled text request returns `Cancelled`; cancelling a stream in progress stops reading; a local cancellation of an accepted media task calls the adapter cancel port once with a fresh token and reports `Cancelled` only when cancellation is confirmed, while `NotCancellable`, an error, or the 35-second timeout reports `ResultUnknown` with the remote ID, stops polling, and preserves the accepted checkpoint; a provider-reported cancelled poll reports `Cancelled` without a second remote cancel call; cancellation during asset download reports `ResultUnknown` with the remote ID and keeps `ResultsAvailable` without calling remote cancel; an adapter timeout preserves the checkpoint.
- **Media tasks**: a fake adapter records submission, query and cancellation counts. Cover a checkpoint failure before sending, a save failure after acceptance that keeps polling without remote cancellation, adapter identity or connection changes, task timeouts, duplicate result indices, and skipping downloads for verified artifacts. A delayed adapter proves that a generate call may outlive the submit timeout up to the generate budget, and that a generate timeout after no acceptance returns `ResultUnknown`; the `app` adapter tests cover the deferred readiness loop and its lease refresh.
- **Adapter sources**: built-in `volcengine` covers Seedream synchronous image generation and Seedance asynchronous submit/poll/cancel; templates cover sync, async polling, price, balance, duplicate models, invalid paths and authentication conflicts; the Wasm port is covered with a scripted fake for submit, resume, cancel and missing read-only capabilities.
- **Price and ratios**: `quote_total` cases for total price, unit price, ranges, currency symbols and overly long decimals; `video_ratios` merging by duration/resolution and default ratios.
- **Text configuration**: `model_reasoning` for unknown models defaulting to low, medium and high, explicit disabling, explicit interface values, relay station intersection and the Anthropic adaptive switch; `model_limits` priority across the limit table, catalog, user configuration and fallback; duplicate and invalid header validation for the three protocols.
- **Generation submission**: Generation uses a declared model schema and project-scoped checkpoints bound to provider identity. Verify strict schema rejection, recovery after restart and no duplicate paid submission.
- **Recovery semantics**: `resume` on `Prepared` without a remote ID returns `ResultUnknown`; when the identity or connection revision changes, recovery still uses saved assets and does not submit; each of the three save-failure timings yields the result in the table; results mixed with bytes do not write `assets`; `files` are not overwritten by later saves.
- **Download**: `MediaTimeouts.download` takes effect; redirect following, no authentication across hosts, private target rejection; magic byte detection and the extension whitelist; 401/403/404/410 trigger one refresh; a download failure returns `ResultUnknown`.
- **Requests**: `VideoMode` arrays, `reference_order` and `{{ref N}}` validation, per-item limits; `RequestTooLarge` budget kinds and image index, upstream 413 mapping; `MessageBlock` video and document blocks; `$defs` stripping from tool schemas; `node_generation` limits.
- **File uploads**: DeepSeek uploads for the three protocols, cache hits, expiry validation, one retry for invalid IDs, the 64 MiB/200 MiB/600 image limits.
- **Semantic schemas and slots**: strict lookup returns only declared schemas; text schemas declare parameters and vision from `ModelConfig`; lowering reports parameters, origins and slot metadata without materializing; repeated inline slots share one attachment and keep one marker per occurrence, matching `reference_order`.
- **Inline asset delivery**: the delivery hook receives byte results before a task succeeds; a hook failure ends in `ResultUnknown` without resubmitting; when the result checkpoint cannot be saved, inline results are still staged and reported as succeeded.
- **Read-only deadlines**: 30 seconds for model lists, 8 seconds for price, 20 seconds for balance; a `Retry-After` exceeding the remaining deadline is not retried.
- **Real protocols**: verification against real providers is not part of the default tests; see `issues/providers-real-protocol-fixtures.md`.

## Open questions

- **Secret storage**: `settings.json` follows the legacy format. This migration uses that storage; whether the system keychain is offered is decided separately; the interface continues to accept separate credentials.
- **Volcengine first-batch model scope (owner decision required)**: the first built-in `volcengine` ships only Seedance 2.5 and Seedream 5.5; whether to add other models and Endpoints used by legacy projects depends on the list the owner actually has access to; the list remains overridable, and account-specific Endpoint IDs are not hard-coded.
- **Template remote model lists (owner decision required)**: master's TS providers could declare `modelsUrl` to fetch models. Template version 1 is frozen and contains only inline lists; whether to add a GET mapping for `models` in an incompatible new version, or only let Wasm plugins provide it, is decided by the owner.
- **Redirect target scope**: whether the private-target rejection rule for download redirects should share the same rules as `connectors` web fetching is confirmed by the owners of both modules; until confirmed, each implements it separately, with the stricter rule.
- **TLS trust roots (owner decision required)**: `reqwest`'s `rustls-tls` uses only the bundled webpki root certificates; enterprise root certificates and self-signed roots in the system trust store are not adopted; switching to the system trust store requires enabling `rustls-tls-native-roots` and changes certificate behavior on each platform. Whether to switch is decided by the owner based on Windows/Linux verification results.
- **Built-in model catalog**: `model_catalog.json` and `model_limits.json` are extracted from `@earendil-works/pi-ai@0.85.1` (MIT) and the legacy limit table, with source notes preserved; whether to update them with releases or independently is decided by usage feedback; this batch uses static data shipped with the release.
