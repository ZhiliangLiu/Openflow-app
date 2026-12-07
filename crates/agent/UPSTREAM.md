# Upstream code

Source: [openai/codex](https://github.com/openai/codex), Apache-2.0.
Pinned revision: `01bc072f45c6283e3af55b9d4ab32f88c9818a91` (2026-12-07).

## Copied files

| Local path | Upstream path | Status | Changes |
|---|---|---|---|
| `LICENSE` | `LICENSE` | verbatim | |
| `NOTICE` | `NOTICE` | verbatim | |
| `src/codex/sandboxing/seatbelt_base_policy.sbpl` | `codex-rs/sandboxing/src/seatbelt_base_policy.sbpl` | verbatim | Added the source header line |
| `src/codex/sandboxing/seatbelt_network_policy.sbpl` | `codex-rs/sandboxing/src/seatbelt_network_policy.sbpl` | verbatim | Added the source header line |
| `src/codex/sandboxing/seatbelt_preferences_policy.sbpl` | `codex-rs/sandboxing/src/seatbelt_preferences_policy.sbpl` | verbatim | Added the source header line |

The crate keeps the upstream `LICENSE` and `NOTICE` at `crates/agent/`.

## Closure result

The dependency closure from `core/src/codex_thread.rs`, `core/src/tools/orchestrator.rs`, `core/src/tools/handlers/unified_exec/exec_command.rs`, `apply-patch/src/lib.rs`, `sandboxing/src/seatbelt.rs`, `core/src/agent/api.rs` and `core/src/compact.rs` covers 482 files in `core` (467 non-test files plus 15 test files) plus 8 files in `apply-patch` and `sandboxing`. 244 of the closure files directly reference excluded crates.

The turn-loop entry directly imports `codex_thread_store`, `codex_rollout`, `codex_history`, `codex_exec_server`, `codex_extension_api`, `codex_models_manager`, `codex_otel`, `rmcp` and `codex_config`. `core/src/session/mod.rs` additionally imports `codex_mcp`, `codex_rmcp_client`, `codex_login`, `codex_core_plugins`, `codex_hooks`, `codex_network_proxy`, `codex_connectors`, `codex_analytics` and `codex_skills`. Truncating those boundaries leaves unresolved types and functions, so copying the turn loop would require vendoring features that the module specification excludes.

Only the three Seatbelt policy files are copied. The turn loop, tool framework, command parsing, patch parser, context compaction and multi-agent orchestration are Openflow-written code outside `src/codex/`.

## Truncated upstream features

| Feature | Why truncated |
|---|---|
| turn loop, session, tasks, state | depends on thread store, rollout, history, exec server, extension API, MCP, config and telemetry |
| tool framework and handlers | depend on `codex_otel`, `codex_features`, `codex_config`, `codex_code_mode` and core session types |
| context and compaction | depend on rollout history, analytics, hooks and HTTP client |
| multi-agent v2 | depends on thread store, rollout trace, guardian and telemetry |
| command parsing and execpolicy | depend on protocol, utils path URI, tree-sitter and Starlark; Openflow implements the known-safe subset |
| apply-patch | depends on `codex_exec_server` and tree-sitter; Openflow implements the patch subset |
| protocol, utils | only needed by the copied turn loop, which is not copied |
| config, MCP, login, plugins, hooks, guardian, realtime, telemetry, rollout, thread store | excluded by the module specification |

## Deleted tests

No upstream tests are copied. The copied `.sbpl` files contain no tests. Sandbox behavior is covered by `crates/agent/tests/sandbox.rs`.
