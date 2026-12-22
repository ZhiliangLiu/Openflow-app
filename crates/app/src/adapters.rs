#[expect(dead_code, reason = "host ports are wired by the app assembly")]
pub(crate) mod attachment_store;
pub(crate) mod automation_store;
pub(crate) mod browser_view;
pub(crate) mod canvas_tools;
pub(crate) mod chat_image;
pub(crate) mod clock;
pub(crate) mod connector_approvals;
pub(crate) mod connector_settings;
pub(crate) mod connector_tools;
pub(crate) mod dialogs;
pub(crate) mod execution_host;
#[expect(dead_code, reason = "host ports are wired by the app assembly")]
pub(crate) mod file_cache;
pub(crate) mod file_manager;
pub(crate) mod legacy_import;
#[expect(dead_code, reason = "host ports are wired by the app assembly")]
pub(crate) mod legacy_providers;
#[expect(dead_code, reason = "host ports are wired by the app assembly")]
pub(crate) mod media_provider_plugin;
pub(crate) mod memory_store;
#[expect(dead_code, reason = "host ports are wired by the app assembly")]
pub(crate) mod model_resolver;
pub(crate) mod model_stream;
pub(crate) mod plugin_agent_extensions;
pub(crate) mod plugin_host;
pub(crate) mod plugin_http;
#[expect(dead_code, reason = "host ports are wired by the app assembly")]
pub(crate) mod plugin_model_catalog;
pub(crate) mod plugin_tool_provider;
#[expect(dead_code, reason = "host ports are wired by the app assembly")]
pub(crate) mod plugin_workspace_read;
pub(crate) mod project_clone;
pub(crate) mod project_export;
pub(crate) mod prompt_help_tools;
pub(crate) mod question_sink;
pub(crate) mod remote_team;
pub(crate) mod run_admission;
pub(crate) mod semantic_tools;
#[expect(dead_code, reason = "host ports are wired by the app assembly")]
pub(crate) mod session_store;
pub(crate) mod skill_catalog;
pub(crate) mod skill_tools;
#[expect(dead_code, reason = "host ports are wired by the app assembly")]
pub(crate) mod team_catalog;
#[expect(dead_code, reason = "host ports are wired by the app assembly")]
pub(crate) mod temporary_session;
#[expect(dead_code, reason = "host ports are wired by the app assembly")]
pub(crate) mod tool_provider;
pub(crate) mod url_opener;
