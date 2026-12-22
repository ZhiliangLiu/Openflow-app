use app::*;

#[expect(dead_code, reason = "host ports are wired by the app assembly")]
#[path = "../../src/adapters/attachment_store.rs"]
mod attachment_store;
#[path = "../../src/adapters/file_cache.rs"]
mod file_cache;
#[path = "../../src/adapters/legacy_providers.rs"]
mod legacy_providers;
#[path = "../../src/adapters/model_resolver.rs"]
mod model_resolver;
#[expect(dead_code, reason = "AgentCoordinator is wired by the app assembly")]
#[path = "../../src/adapters/session_store.rs"]
mod session_store;
#[expect(dead_code, reason = "plugin teams are wired by the app assembly")]
#[path = "../../src/adapters/team_catalog.rs"]
mod team_catalog;
#[expect(dead_code, reason = "host ports are wired by the app assembly")]
#[path = "../../src/adapters/temporary_session.rs"]
mod temporary_session;
#[expect(dead_code, reason = "host ports are wired by the app assembly")]
#[path = "../../src/adapters/tool_provider.rs"]
mod tool_provider;

mod adapters {
    pub(crate) use crate::attachment_store;
}

mod agent_integration;
mod agent_providers_ports;
mod agent_queries;
mod asset_library;
mod common;
mod connectors_integration;
mod connectors_tools;
mod connectors_typed;
mod directories;
mod documents;
mod legacy_import;
mod lock_contention;
mod media_provider_plugin;
mod media_trash_revision;
mod personalization;
mod plugin_scope;
mod plugins;
mod project_lifecycle;
mod project_migration;
mod project_overview;
mod project_scope;
mod prompt_help;
mod provider_settings;
mod route_entrypoints;
mod runtime_bridge;
mod scopes;
mod semantic_agent;
mod semantic_agent_runtime;
mod semantic_canvas_api;
mod generation_node_entity_workflow;
mod semantic_entity_create;
mod semantic_generation;
mod semantic_generation_compile;
mod semantic_generation_ledger;
mod semantic_history;
mod semantic_recipe_api;
mod semantic_transactions;
mod semantic_writer;
mod skills;
mod startup;
mod task_integration;
mod templates;
mod test_support_smoke;
mod text_search;
mod ui_support_events;
