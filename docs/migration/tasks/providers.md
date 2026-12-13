# providers work order

## 1. Overview

Implement the protocol boundary for text and media providers: three-protocol text streams for `agent` to consume, and media tasks, checkpoints and adapter ports for `app` to assemble. The public contract is defined by the [providers specification](../../architecture/modules/providers.md) and `crates/providers/src/contracts.rs`.

## 2. Implementation conventions

- Work in a separate worktree. Modify only the files listed in this work order.
- Implementation and interface code contains no comments; outside tests, avoid `unwrap`, `panic!` and `unsafe`.
- Use only dependencies already registered in the module specification; T2 modifies the manifest and the root lock file.
- Use the existing `types` task events, `logging::Secret` and structured logging. Media artifacts and checkpoints are saved by `app` through `workspace`.
- The test server listens only on the loopback address; do not send real provider requests; fixtures contain no secrets.
- Follow the [Rust conventions](../../../crates/AGENTS.md); finally review with code-review-skill and run section 7.

## 3. Dependency graph and parallel order

| Wave | Task | Prerequisites and ownership |
|---|---|---|
| 1 | T1 protocol samples and model catalog | Can run in parallel with T2; only creates catalog data and test fixtures. |
| 2 | T2 contracts and crate assembly | Depends on the specification; solely owns `contracts.rs`, module declarations, `Cargo.toml` and the root `Cargo.lock`. |
| 3 | T3 text, T4 media flow, T5 adapter sources | Parallel by file after T2; T5 uses the `MediaProviderPlugin` port fixed by T2. |
| 4 | T6 independent acceptance | T3–T5 complete; merged by the `providers` owner, who runs the release checks. |

Once the text contract is stable, `agent` can implement tests with a scripted model stream; real integration is accepted through `app` integration.

## 4. Files

| Path | Responsibility |
|---|---|
| `crates/providers/Cargo.toml`, `Cargo.lock` | Dependencies and lock file |
| `crates/providers/src/providers.rs` | Crate root and module declarations |
| `crates/providers/src/contracts.rs` | Public API, errors, media ports and stable codes |
| `crates/providers/src/text.rs` | Three-protocol requests, SSE streams, tool fragments, model lists |
| `crates/providers/src/text_config.rs` | Legacy configuration rules, model limits and reasoning levels |
| `crates/providers/src/model_catalog.json` | Text model capabilities extracted from pi-ai 0.85.1 |
| `crates/providers/src/model_limits.json` | Legacy context and output limit table |
| `crates/providers/THIRD_PARTY_NOTICES.md` | Catalog data sources and licenses |
| `crates/providers/src/media.rs` | Media flow, download, cancellation, progress and terminal states |
| `crates/providers/src/template.rs` | Declarative template parsing, mapping, polling and read-only operations |
| `crates/providers/src/builtin.rs` | `volcengine` Seedream/Seedance adapter |
| `crates/providers/tests/{text_protocols,text_config,media_recovery,media_adapters}.rs` | Protocol, configuration, recovery and adapter acceptance |

In the table, the `src/` shorthand refers to `crates/providers/src/`.

## 5. Data flow

```text
TextRequest → TextClient → three protocols → TextEvent → agent
MediaRequest → MediaClient → adapter submit and query → TaskEvent → app
                       ↕
             TaskCheckpointSink ← app → workspace
```

## 6. Tasks

### T1 Protocol samples and model catalog

- **Purpose**　Base the three-protocol event mapping and model capability decisions on reproducible samples.
- **Prerequisites**　Read `master:apps/server/src/utils/ai/provider.ts`, `modelContextLimits.ts`, `models.ts`, and `master:apps/server/src/lib/modelReasoning.ts`. Read `dist/providers/data/*.json` of `@earendil-works/pi-ai@0.85.1`.
- **Files**　Create `src/model_catalog.json`, `src/model_limits.json`, `THIRD_PARTY_NOTICES.md`; test fixtures are inlined directly in `tests/text_protocols.rs`.
- **Interfaces**　Use `TextClient::stream`, `list_models`, `model_limits` and `model_reasoning` as verification entry points.
- **Steps**　Build sanitized SSE samples for OpenAI Chat, OpenAI Responses and Anthropic per the official documentation; cover text, thinking, interleaved tool fragments, parallel calls, usage, finish reasons, errors and cancellation. From pi-ai 0.85.1 extract `id`, `provider`, `api`, `reasoning`, `contextWindow`, `maxTokens`, `thinkingLevelMap`, `thinkingFormat` and the reasoning fields in `compat`. From the legacy limit table extract complete IDs and limits, preserving normalization, suffixes, date aliases and distilled-name exclusion rules.
- **Caveats**　Do not write real secrets, signed URLs, prompts or replies into fixtures. Catalog data keeps only fields used by this module; record the source and the MIT license.
- **Logging and localization**　No logging, no i18n; this task produces only static data and fixtures.
- **Tests and completion criteria**　`cargo test -p providers --test integration -- text_protocols:: text_config::` passes; `jq empty src/model_catalog.json src/model_limits.json` passes.

### T2 Fix interfaces and crate assembly

- **Purpose**　Give parallel implementations and callers the same types, errors and file boundaries.
- **Prerequisites**　T1's protocol and catalog conclusions; the module specification's public contract.
- **Files**　Modify `src/contracts.rs`, `src/providers.rs`, `crates/providers/Cargo.toml`, the root `Cargo.lock`; create compilable stubs for `src/{text,text_config,media,template,builtin}.rs`.
- **Interfaces**　Define `TextClient`, `ProviderConfig`, `ModelConfig`, `TextRequest`, `TextEvent`, `MediaClient`, `MediaProviderPlugin`, `TaskCheckpointSink`, `MediaCheckpoint`, `ProviderError` and `AppError` conversions per the module specification. `MediaProviderPlugin` includes `descriptor`, `adapter_identity`, `generate`, `resume`, `cancel`, `price`, `balance`.
- **Steps**　Pin `reqwest` (rustls, stream), `eventsource-stream`, `futures`, `tokio`, `async-stream`, `url`, `sha2`, `base64`, `regex`, `unicode-normalization`, `serde`, `serde_json`, `thiserror`; test dependency `wiremock`. Implement stable error codes, the argument mapping for `ProviderError -> AppError`, and stage codes `providers.submitting/polling/downloading`. `ProviderRegistry` rejects duplicate registrations by ID.
- **Caveats**　Stage codes must have exactly two segments; public data structures are `#[non_exhaustive]`; `MediaType` does not use a `Kind` suffix; `CancellationToken` is re-exported from `types`.
- **Logging and localization**　No business logging; error and stage codes are mapped by `ui`, with keys shaped like `error.providers.*`.
- **Tests and completion criteria**　After `cargo build -p providers` generates the lock file, `cargo build -p providers --locked` and `cargo metadata --locked --no-deps --format-version 1` pass.

### T3 Text streams and model catalog

- **Purpose**　Preserve the legacy provider configuration and give the Agent text events that are consistent across protocols.
- **Prerequisites**　T2; T1's three-protocol samples and catalog data.
- **Files**　Modify `src/text.rs`, `src/text_config.rs`; create `tests/text_protocols.rs`, `tests/text_config.rs`.
- **Interfaces**　Implement `TextClient::{new,stream,list_models}`, `model_limits`, `model_reasoning`, `quote_total`, `video_ratios`.
- **Steps**　Implement `getProviderBaseUrl` address normalization, auth headers and custom header overrides, text and image budgets, SSE parsing and cancellation. For Chat, assemble by tool index; for Responses, keep output item IDs and call IDs; for Anthropic, close blocks by content block and signature. Model lists handle Anthropic cursor pagination and a 30-second timeout. `model_limits` follows the order: legacy table, catalog, user configuration, fallback; `model_reasoning` preserves the relay-station intersection and the Anthropic adaptive switch.
- **Caveats**　Do not write prompts, replies or request bodies to logs; sanitize secrets and URL query parameters in error messages first. A pre-cancel returns `Cancelled`; a broken stream missing the finish marker returns `BadResponse`.
- **Logging and localization**　`debug` records protocol, model ID, byte count and duration; deltas and fragments are at most `trace`. Error codes are localized by `ui`; no UI copy is returned.
- **Tests and completion criteria**　`cargo test -p providers --test integration -- text_protocols:: text_config::` passes. Cover three-protocol event sequences, interleaved tools, thinking, usage, finish reasons, cancellation, budgets, pagination and model capabilities.

### T4 Media flow and checkpoints

- **Purpose**　Bring the submission boundary, remote ID, cancellation and final result into one task to prevent duplicate payment caused by unknown states.
- **Prerequisites**　T2 media contracts.
- **Files**　Modify `src/media.rs`; create `tests/media_recovery.rs`.
- **Interfaces**　Implement `MediaClient::{new,generate,resume,price,balance}`, `ProviderRegistry` registration and lookup, and `MediaCheckpoint::effective_stage`.
- **Steps**　After `Started`, save `Prepared` first; a save failure before sending returns `NotSubmitted`. After acceptance, save `Accepted`; if saving fails, keep the remote ID in memory, continue polling and downloading, and emit `providers.checkpoint_unsaved`, without attempting remote cancellation; a failure saving the result list returns `ResultUnknown`. Time the generate budget (declared `generate` plus `readiness`), task and download deadlines declared by the adapter. Save the result count and persistable URLs first (write `assets` only when all are URLs), then download the URLs as bytes; a download failure returns `ResultUnknown`, and 401/403/404/410 first refreshes the address once. Recovery prefers verified indices and saved assets, without replaying the submission; `Prepared` with no remote ID returns `ResultUnknown`. Validate duplicate/out-of-range indices. When the identity or connection revision changes, recovery is still allowed; only re-submission is prohibited.
- **Caveats**　Signed URLs may enter the local checkpoint but must not enter logs; the `Verified` set only skips downloads and does not delete checkpoint evidence; the per-item media limit is 100 MiB; when cancelling a local wait without remote confirmation, use `ResultUnknown`.
- **Logging and localization**　The `task_id` field records start, submit, poll, download and terminal state; checkpoint failures and unknown results are logged at `warn`; prompts and file contents are not recorded.
- **Tests and completion criteria**　`cargo test -p providers --test integration media_recovery::` passes. Cover pre-send failure, continuing after a save failure post-acceptance, result-save failure, recovery after an identity change, download timeout and refresh, verified indices, duplicate indices and round-tripping of legacy asset fields.

### T5 Adapter sources

- **Purpose**　Make built-in Rust and declarative templates share the same submission, recovery and cancellation boundary.
- **Prerequisites**　T2 ports, T4 flow.
- **Files**　Modify `src/template.rs`, `src/builtin.rs`; create `tests/media_adapters.rs`.
- **Interfaces**　Implement `TemplateAdapter::parse`, `ProviderRegistry::register_template`, and the `volcengine` `MediaProviderPlugin`.
- **Steps**　Register a template only after full validation: version, ID, label/icon/rules, base URL, authentication conflicts, model uniqueness, paths, request methods, status classification, JSON Pointers and `assetOrigins`. Implement synchronous assets, asynchronous remote ID/polling, price and balance. `volcengine` exposes Seedream and Seedance through one provider and supports `baseUrl`, `videoModel` and `imageModel` overrides; images are synchronous, videos asynchronous, cancellation uses DELETE; price and balance are unsupported.
- **Caveats**　Template GETs carry no JSON body; asynchronous polling is GET only; remote IDs are single-segment percent-encoded; do not write credentials or URL query parameters into errors.
- **Logging and localization**　Reuse T4's `task_id` logging; unknown template fields are logged at `debug`. Error codes reuse `providers.*`.
- **Tests and completion criteria**　`cargo test -p providers --test integration media_adapters::` passes. Cover template sync, async, price, balance, duplicate models, invalid paths and authentication conflicts; Volcengine images, videos, cancellation and continuing after a save failure post-acceptance.

### T6 Review and handoff

- **Purpose**　Verify that the implementation matches the contract, for `agent` and `app` to use.
- **Prerequisites**　T3–T5.
- **Files**　Update the module specification's acceptance points and evidenced failures.
- **Interfaces**　Compare `src/contracts.rs` with the specification; check caller imports and stable codes.
- **Steps**　Run code-review-skill and check credential sanitization, SSE completion boundaries, cancellation, checkpoint recovery and the dependency graph. Record text first-event latency, download peak memory and cancellation drain.
- **Logging and localization**　Confirm that no prompts, replies or file contents reach `info` or above; deliver the error code and stage code tables.
- **Tests and completion criteria**　Run section 7 and record platform and results.

## 7. Final acceptance

```sh
cargo fmt --check
cargo build -p providers --locked
cargo clippy -p providers --locked --all-targets -- --deny warnings
cargo test -p providers --locked
cargo metadata --locked --no-deps --format-version 1
git diff --check
```

All commands exit 0. Acceptance follows the module specification.
