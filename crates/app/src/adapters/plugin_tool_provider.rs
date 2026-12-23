use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Weak;
use std::time::Duration;

use agent::{
    AgentError, ExecutionMode, Tool, ToolAccess, ToolContext, ToolDefinition, ToolError,
    ToolInvocation, ToolOutput, ToolProvider, ToolRequest, ToolScope,
};
use serde_json::Value;
use types::CancellationToken;

use crate::plugin_assistant::tool_model_name;
use crate::{AppHandle, PortFuture, Shared};

const MAX_TOOL_SCHEMA_BYTES: u64 = 64 * 1024;

fn is_chinese_locale(locale: &str) -> bool {
    locale.starts_with("zh")
}

pub(crate) fn plugin_busy_tool_message(locale: &str, plugin_name: &str) -> String {
    if is_chinese_locale(locale) {
        format!(
            "插件 {plugin_name} 正在执行其他操作（例如节点动作），这个工具暂时不可用。可以先做别的步骤，稍后再试一次；不要连续重试。"
        )
    } else {
        format!(
            "Plugin {plugin_name} is running another operation (such as a node action), so this tool is unavailable right now. You can do other steps first and try again later; do not retry repeatedly."
        )
    }
}

fn plugin_tool_error_message(
    locale: &str,
    plugin_name: &str,
    error: &plugins::PluginError,
) -> String {
    if is_chinese_locale(locale) {
        match error.code() {
            plugins::PluginErrorCode::Timeout => {
                format!("插件 {plugin_name} 执行工具超时，请稍后重试。")
            }
            plugins::PluginErrorCode::PermissionDenied => {
                format!("插件 {plugin_name} 没有执行此操作的权限。")
            }
            plugins::PluginErrorCode::StaleHandle => {
                format!("插件 {plugin_name} 已停用或更新，这个工具暂时不可用。")
            }
            _ => format!("插件 {plugin_name} 暂时不可用，请稍后重试。"),
        }
    } else {
        match error.code() {
            plugins::PluginErrorCode::Timeout => {
                format!("Plugin {plugin_name} timed out while running the tool.")
            }
            plugins::PluginErrorCode::PermissionDenied => {
                format!("Plugin {plugin_name} is not allowed to run this tool.")
            }
            plugins::PluginErrorCode::StaleHandle => {
                format!("Plugin {plugin_name} is disabled or updated, so the tool is unavailable.")
            }
            _ => format!("Plugin {plugin_name} is temporarily unavailable."),
        }
    }
}

pub(crate) fn convert_plugin_tool_output(output: plugins::ToolOutput) -> ToolOutput {
    if output.is_error() {
        ToolOutput::failure(output.text())
    } else {
        ToolOutput::text(output.text())
    }
}

fn run_scope_for(scope: ToolScope) -> Option<plugins::RunScope> {
    match scope {
        ToolScope::Main => Some(plugins::RunScope::Main),
        ToolScope::Child => Some(plugins::RunScope::Child),
        ToolScope::Scheduled => Some(plugins::RunScope::Scheduled),
        ToolScope::PromptHelp => None,
        _ => None,
    }
}

fn load_tool_schema(unpacked: &Path, relative: &str) -> Option<Value> {
    let mut path = PathBuf::from(unpacked);
    let mut segments = 0_usize;
    for segment in relative.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." || segment.contains('\\') {
            return None;
        }
        path.push(segment);
        segments += 1;
    }
    if segments == 0 {
        return None;
    }
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) => {
            logging::debug!(error = %error, "app.plugin_skipped");
            return None;
        }
    };
    if metadata.file_type().is_symlink()
        || !metadata.is_file()
        || metadata.len() > MAX_TOOL_SCHEMA_BYTES
    {
        return None;
    }
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            logging::debug!(error = %error, "app.plugin_skipped");
            return None;
        }
    };
    match serde_json::from_slice(&bytes) {
        Ok(schema) => Some(schema),
        Err(error) => {
            logging::debug!(error = %error, "app.plugin_skipped");
            None
        }
    }
}

struct PluginTool {
    handle: Weak<Shared>,
    plugin_id: plugins::PluginId,
    plugin_name: String,
    tool_name: String,
    definition: ToolDefinition,
}

impl Tool for PluginTool {
    fn definition(&self) -> ToolDefinition {
        self.definition.clone()
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            if context.cancel.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Err(ToolError::Failed("app.closed".to_owned()));
            };
            let locale = rust_i18n::locale().to_string();
            let available = handle
                .0
                .plugins
                .assistant_plugin_snapshot()
                .into_iter()
                .any(|snapshot| {
                    snapshot.plugin_id == self.plugin_id
                        && snapshot
                            .switches
                            .enabled(plugins::AssistantContribution::Tools)
                        && snapshot.content_allows_tool(&self.tool_name)
                        && snapshot
                            .contributions
                            .tools()
                            .iter()
                            .any(|tool| tool.name() == self.tool_name.as_str())
                });
            if !available {
                let error =
                    plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle);
                return Ok(ToolOutput::failure(plugin_tool_error_message(
                    &locale,
                    &self.plugin_name,
                    &error,
                )));
            }
            let arguments_json = serde_json::to_string(&call.arguments)
                .map_err(|_| ToolError::InvalidArguments("arguments".to_owned()))?;
            match handle
                .0
                .plugins
                .assistant_invoke_tool(
                    &self.plugin_id,
                    &self.tool_name,
                    &arguments_json,
                    context.cancel.clone(),
                )
                .await
            {
                Ok(output) => Ok(convert_plugin_tool_output(output)),
                Err(error) => {
                    if context.cancel.is_cancelled()
                        || error.code() == plugins::PluginErrorCode::Cancelled
                    {
                        return Err(ToolError::Cancelled);
                    }
                    let message = if error.code() == plugins::PluginErrorCode::PluginBusy {
                        plugin_busy_tool_message(&locale, &self.plugin_name)
                    } else {
                        plugin_tool_error_message(&locale, &self.plugin_name, &error)
                    };
                    Ok(ToolOutput::failure(message))
                }
            }
        })
    }
}

pub(crate) struct PluginToolProvider {
    handle: Weak<Shared>,
}

impl PluginToolProvider {
    pub(crate) fn new(handle: Weak<Shared>) -> Self {
        Self { handle }
    }
}

impl ToolProvider for PluginToolProvider {
    fn tools<'a>(
        &'a self,
        request: ToolRequest,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Ok(Vec::new());
            };
            let Some(scope) = run_scope_for(request.scope) else {
                return Ok(Vec::new());
            };
            let locale = rust_i18n::locale().to_string();
            let snapshots = handle.0.plugins.assistant_plugin_snapshot();
            let mut tools: Vec<Arc<dyn Tool>> = Vec::new();
            for snapshot in snapshots {
                if !snapshot
                    .switches
                    .enabled(plugins::AssistantContribution::Tools)
                {
                    continue;
                }
                let Some(unpacked) = snapshot.unpacked_dir.as_deref() else {
                    continue;
                };
                for contribution in snapshot.contributions.tools() {
                    if cancel.is_cancelled() {
                        return Err(AgentError::Cancelled);
                    }
                    if !snapshot.content_allows_tool(contribution.name()) {
                        continue;
                    }
                    if !contribution.scopes().contains(&scope) {
                        continue;
                    }
                    let Some(schema) = load_tool_schema(unpacked, contribution.parameters_schema())
                    else {
                        continue;
                    };
                    let description = handle.0.plugins.assistant_plugin_text(
                        &snapshot.plugin_id,
                        &locale,
                        contribution.description_key(),
                    );
                    let name = tool_model_name(&snapshot.plugin_id, contribution.name());
                    let (access, execution_mode) = match contribution.access() {
                        plugins::AssistantToolAccess::Read => {
                            (ToolAccess::ReadOnly, ExecutionMode::Parallel)
                        }
                        plugins::AssistantToolAccess::Write => {
                            (ToolAccess::Mutating, ExecutionMode::Sequential)
                        }
                    };
                    let definition = ToolDefinition::new(name, description, schema)
                        .with_access(access)
                        .with_execution_mode(execution_mode)
                        .with_timeout(Duration::from_secs(u64::from(contribution.timeout_secs())))
                        .with_plugin(snapshot.plugin.clone());
                    tools.push(Arc::new(PluginTool {
                        handle: Weak::clone(&self.handle),
                        plugin_id: snapshot.plugin_id.clone(),
                        plugin_name: snapshot.plugin.name.clone(),
                        tool_name: contribution.name().to_owned(),
                        definition,
                    }));
                }
            }
            Ok(tools)
        })
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use agent::{
        SessionHandle, ToolAccess, ToolInvocation, ToolProvider, ToolRequest, ToolScope,
        WorkspaceId,
    };
    use serde_json::json;

    use super::*;
    use crate::plugin_assistant::app_tests::{manifest, v1_4_package};
    use crate::plugin_assistant::tool_model_name;
    use crate::test_support::TestAppHarness;
    use crate::*;
    use plugins::test_support::{
        INTERACTIVE_V1_4_TOOL_SCHEMA, interactive_v1_4_minimal, interactive_v1_4_package,
    };

    struct NoQuestions;

    impl agent::QuestionSink for NoQuestions {
        fn ask(
            &self,
            _request: agent::QuestionRequest,
            _cancel: CancellationToken,
        ) -> futures::future::BoxFuture<'_, Result<agent::QuestionAnswer, AgentError>> {
            Box::pin(async { Err(AgentError::QuestionInvalid) })
        }
    }

    fn tool_context(cancel: CancellationToken) -> ToolContext {
        ToolContext::new(
            RunId::new(),
            SessionHandle::for_snapshot(),
            cancel,
            Arc::new(NoQuestions),
        )
    }

    async fn install_tools_plugin(harness: &TestAppHarness) -> plugins::PluginId {
        let manifest_toml = manifest(
            "example.tools",
            "Tools Plugin",
            "1.0.0",
            "assistant_tools = true\n",
            "short_name = \"tools\"\n\n[[contributions.assistant.tools]]\nname = \"lookup\"\ndescription_key = \"tools.lookup.description\"\nparameters_schema = \"tools/lookup.schema.json\"\naccess = \"read\"\nscopes = [\"main\"]\ntimeout_secs = 42\n\n[[contributions.assistant.tools]]\nname = \"write_note\"\ndescription_key = \"tools.lookup.description\"\nparameters_schema = \"tools/lookup.schema.json\"\naccess = \"write\"\nscopes = [\"main\", \"child\", \"scheduled\"]\n",
        );
        let installed = harness
            .install_plugin_package(v1_4_package(
                &manifest_toml,
                &[(
                    "tools/lookup.schema.json",
                    INTERACTIVE_V1_4_TOOL_SCHEMA.as_bytes(),
                )],
            ))
            .await
            .expect("install tools plugin");
        installed.plugin().clone()
    }

    #[tokio::test]
    async fn plugin_tools_map_names_schemas_access_scopes_and_switches() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let plugin = install_tools_plugin(&harness).await;
        let provider = PluginToolProvider::new(Arc::downgrade(&handle.0));
        let main_request =
            ToolRequest::new(WorkspaceId::new(), RunId::new(), ToolScope::Main);
        let tools = provider
            .tools(main_request, CancellationToken::new())
            .await
            .expect("tools");
        assert_eq!(tools.len(), 2);
        let lookup_name = tool_model_name(&plugin, "lookup");
        let lookup = tools
            .iter()
            .find(|tool| tool.definition().name == lookup_name)
            .expect("lookup tool");
        let definition = lookup.definition();
        assert!(definition.name.starts_with("plg_"));
        assert_eq!(
            definition.description,
            "Lookup"
        );
        assert_eq!(
            definition.parameters,
            serde_json::from_str::<Value>(INTERACTIVE_V1_4_TOOL_SCHEMA).expect("schema")
        );
        assert_eq!(definition.access, ToolAccess::ReadOnly);
        assert_eq!(definition.execution_mode, ExecutionMode::Parallel);
        assert_eq!(definition.timeout, Some(Duration::from_secs(42)));
        let plugin_ref = definition.plugin.expect("plugin ref");
        assert_eq!(plugin_ref.id, plugin.as_str());
        assert_eq!(plugin_ref.name, "Tools Plugin");

        let write_name = tool_model_name(&plugin, "write_note");
        let write = tools
            .iter()
            .find(|tool| tool.definition().name == write_name)
            .expect("write tool");
        let write_definition = write.definition();
        assert_eq!(write_definition.access, ToolAccess::Mutating);
        assert_eq!(write_definition.execution_mode, ExecutionMode::Sequential);
        assert_eq!(write_definition.timeout, Some(Duration::from_secs(60)));

        let child_request =
            ToolRequest::new(WorkspaceId::new(), RunId::new(), ToolScope::Child);
        let child_tools = provider
            .tools(child_request, CancellationToken::new())
            .await
            .expect("child tools");
        assert_eq!(child_tools.len(), 1);
        assert_eq!(child_tools[0].definition().name, write_name);

        let scheduled_request =
            ToolRequest::new(WorkspaceId::new(), RunId::new(), ToolScope::Scheduled);
        let scheduled_tools = provider
            .tools(scheduled_request, CancellationToken::new())
            .await
            .expect("scheduled tools");
        assert_eq!(scheduled_tools.len(), 1);
        assert_eq!(scheduled_tools[0].definition().name, write_name);

        let request = ToolRequest::new(WorkspaceId::new(), RunId::new(), ToolScope::PromptHelp);
        let hidden = provider
            .tools(request, CancellationToken::new())
            .await
            .expect("hidden tools");
        assert!(hidden.is_empty());

        handle
            .set_plugin_assistant_contribution(
                &plugin,
                AssistantContribution::Tools,
                false,
            )
            .await
            .expect("disable tools");
        let empty = provider
            .tools(
                ToolRequest::new(WorkspaceId::new(), RunId::new(), ToolScope::Main),
                CancellationToken::new(),
            )
            .await
            .expect("tools off");
        assert!(empty.is_empty());
        let disabled = lookup
            .execute(
                ToolInvocation {
                    call_id: "call-2".to_owned(),
                    name: lookup_name,
                    arguments: json!({"query": "value"}),
                },
                tool_context(CancellationToken::new()),
            )
            .await
            .expect("disabled output");
        assert!(disabled.failed);
        assert!(disabled.text_content().contains("Tools Plugin"));
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn plugin_tool_execute_maps_outputs_busy_errors_and_cancellation() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let installed = harness
            .install_plugin_package(interactive_v1_4_package(&interactive_v1_4_minimal()))
            .await
            .expect("install");
        let plugin = installed.plugin().clone();
        let provider = PluginToolProvider::new(Arc::downgrade(&handle.0));
        let tools = provider
            .tools(
                ToolRequest::new(WorkspaceId::new(), RunId::new(), ToolScope::Main),
                CancellationToken::new(),
            )
            .await
            .expect("tools");
        let lookup = tools
            .iter()
            .find(|tool| tool.definition().name == tool_model_name(&plugin, "lookup"))
            .expect("lookup");
        let invocation = || ToolInvocation {
            call_id: "call-1".to_owned(),
            name: tool_model_name(&plugin, "lookup"),
            arguments: json!({"query": "value"}),
        };
        let output = lookup
            .execute(invocation(), tool_context(CancellationToken::new()))
            .await
            .expect("execute tool");
        assert!(!output.failed);
        assert_eq!(output.text_content(), "tool result");

        let cancel = CancellationToken::new();
        cancel.cancel();
        let cancelled = lookup
            .execute(invocation(), tool_context(cancel))
            .await
            .expect_err("cancelled tool");
        assert!(matches!(cancelled, ToolError::Cancelled));

        let canvas = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas");
        let symbol = SymbolId::parse("shot").expect("symbol");
        handle
            .test_reserve_running_action(&plugin, installed.generation(), &canvas, &symbol)
            .expect("reserve action");
        let busy = lookup
            .execute(invocation(), tool_context(CancellationToken::new()))
            .await
            .expect("busy output");
        assert!(busy.failed);
        assert!(busy.text_content().contains("Example Assistant"));
        handle
            .test_release_running_action(&plugin, &canvas, &symbol)
            .expect("release action");

        let failed = convert_plugin_tool_output(plugins::ToolOutput::new("plugin failed", true));
        assert!(failed.failed);
        assert_eq!(failed.text_content(), "plugin failed");
        let succeeded =
            convert_plugin_tool_output(plugins::ToolOutput::new("plugin ok", false));
        assert!(!succeeded.failed);
        assert_eq!(succeeded.text_content(), "plugin ok");

        let chinese = plugin_busy_tool_message("zh-CN", "示例插件");
        assert_eq!(
            chinese,
            "插件 示例插件 正在执行其他操作（例如节点动作），这个工具暂时不可用。可以先做别的步骤，稍后再试一次；不要连续重试。"
        );
        assert!(plugin_busy_tool_message("en", "Example").contains("Plugin Example"));

        let generation = handle.plugin_inventory().expect("inventory").generation();
        handle
            .set_plugin_enabled(PluginEnableRequest::new(plugin.clone(), generation, false))
            .await
            .expect("disable plugin");
        let unavailable = lookup
            .execute(invocation(), tool_context(CancellationToken::new()))
            .await
            .expect("unavailable output");
        assert!(unavailable.failed);
        assert!(unavailable.text_content().contains("Example Assistant"));
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn plugin_tools_respect_content_selection_for_listing_and_execution() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let plugin = install_tools_plugin(&harness).await;
        let provider = PluginToolProvider::new(Arc::downgrade(&handle.0));
        let main_request = || ToolRequest::new(WorkspaceId::new(), RunId::new(), ToolScope::Main);
        let tools = provider
            .tools(main_request(), CancellationToken::new())
            .await
            .expect("tools");
        assert_eq!(tools.len(), 2);
        let lookup_name = tool_model_name(&plugin, "lookup");
        let write_name = tool_model_name(&plugin, "write_note");
        let lookup = tools
            .iter()
            .find(|tool| tool.definition().name == lookup_name)
            .expect("lookup tool")
            .clone();
        let write = tools
            .iter()
            .find(|tool| tool.definition().name == write_name)
            .expect("write tool")
            .clone();

        handle
            .0
            .plugins
            .state_mut()
            .plugins
            .get_mut(&plugin)
            .expect("plugin")
            .content_selection = Some(plugins::ContentSelection {
                tools: vec!["lookup".to_owned()],
                ..Default::default()
            });

        let tools = provider
            .tools(main_request(), CancellationToken::new())
            .await
            .expect("filtered tools");
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].definition().name, lookup_name);
        let invocation = |name: String| ToolInvocation {
            call_id: "call-1".to_owned(),
            name,
            arguments: json!({"query": "value"}),
        };
        let selected = lookup
            .execute(
                invocation(lookup_name.clone()),
                tool_context(CancellationToken::new()),
            )
            .await
            .expect("selected tool output");
        assert!(!selected.failed);
        assert_eq!(selected.text_content(), "tool result");
        let disabled = write
            .execute(
                invocation(write_name),
                tool_context(CancellationToken::new()),
            )
            .await
            .expect("disabled tool output");
        assert!(disabled.failed);
        assert!(disabled.text_content().contains("Tools Plugin"));
        harness.shutdown().await.expect("shutdown");
    }
}
