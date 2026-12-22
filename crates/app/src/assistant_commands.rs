use std::sync::Weak;

use types::CancellationToken;

use crate::*;

const MAX_COMMAND_ARGS_CHARS: usize = 4_096;

pub(crate) struct AssistantCommandRegistry {
    handle: Weak<Shared>,
}

impl AssistantCommandRegistry {
    pub(crate) fn new(handle: Weak<Shared>) -> Self {
        Self { handle }
    }

    pub(crate) fn commands(&self) -> Vec<AssistantCommandView> {
        let Some(handle) = self.handle.upgrade().map(AppHandle) else {
            return Vec::new();
        };
        let locale = rust_i18n::locale().to_string();
        let snapshots = handle.0.plugins.assistant_plugin_snapshot();
        let mut commands = Vec::new();
        for snapshot in snapshots {
            if !snapshot
                .switches
                .enabled(AssistantContribution::Commands)
            {
                continue;
            }
            let Some(short_name) = snapshot.short_name.as_deref() else {
                continue;
            };
            for command in snapshot.contributions.commands() {
                let label = handle.0.plugins.assistant_plugin_text(
                    &snapshot.plugin_id,
                    &locale,
                    command.label_key(),
                );
                let description = handle.0.plugins.assistant_plugin_text(
                    &snapshot.plugin_id,
                    &locale,
                    command.description_key(),
                );
                commands.push(AssistantCommandView::new(
                    snapshot.plugin_id.clone(),
                    snapshot.plugin.name.clone(),
                    short_name.to_owned(),
                    command.name().to_owned(),
                    format!("/{short_name}:{}", command.name()),
                    label,
                    description,
                ));
            }
        }
        commands
    }

    pub(crate) async fn run(
        &self,
        session_id: &str,
        short_name: &str,
        name: &str,
        args: &str,
    ) -> Result<AssistantCommandResult, AssistantCommandError> {
        let Some(handle) = self.handle.upgrade().map(AppHandle) else {
            return Err(AssistantCommandError::Unavailable);
        };
        let snapshot = handle
            .0
            .plugins
            .assistant_plugin_snapshot()
            .into_iter()
            .find(|snapshot| {
                snapshot
                    .switches
                    .enabled(AssistantContribution::Commands)
                    && snapshot.short_name.as_deref() == Some(short_name)
                    && snapshot
                        .contributions
                        .commands()
                        .iter()
                        .any(|command| command.name() == name)
            })
            .ok_or(AssistantCommandError::Unavailable)?;
        if args.chars().count() > MAX_COMMAND_ARGS_CHARS {
            return Err(AssistantCommandError::ArgsTooLong);
        }
        match handle
            .0
            .plugins
            .assistant_run_command(
                &snapshot.plugin_id,
                name,
                args,
                session_id,
                CancellationToken::new(),
            )
            .await
        {
            Ok(result) => Ok(convert_command_result(result)),
            Err(error) if error.code() == plugins::PluginErrorCode::PluginBusy => {
                Err(AssistantCommandError::Busy)
            }
            Err(error) => Err(AssistantCommandError::Failed(AppError::from(error))),
        }
    }
}

fn convert_command_result(result: plugins::CommandResult) -> AssistantCommandResult {
    match result {
        plugins::CommandResult::None => AssistantCommandResult::None,
        plugins::CommandResult::InsertText(text) => AssistantCommandResult::InsertText(text),
        plugins::CommandResult::Toast(text) => AssistantCommandResult::Toast(text),
    }
}

impl AppHandle {
    pub fn assistant_commands(&self) -> Vec<AssistantCommandView> {
        AssistantCommandRegistry::new(Arc::downgrade(&self.0)).commands()
    }

    pub async fn run_assistant_command(
        &self,
        session_id: impl Into<String>,
        short_name: impl Into<String>,
        name: impl Into<String>,
        args: impl Into<String>,
    ) -> Result<AssistantCommandResult, AssistantCommandError> {
        let session_id = session_id.into();
        let short_name = short_name.into();
        let name = name.into();
        let args = args.into();
        let handle = self.clone();
        match self
            .0
            .runtime
            .spawn(async move {
                AssistantCommandRegistry::new(Arc::downgrade(&handle.0))
                    .run(&session_id, &short_name, &name, &args)
                    .await
            })
            .await
        {
            Ok(result) => result,
            Err(error) => Err(AssistantCommandError::Failed(join_error(error))),
        }
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use super::*;
    use crate::test_support::TestAppHarness;
    use crate::*;
    use plugins::test_support::{interactive_v1_4_minimal, interactive_v1_4_package};

    #[test]
    fn command_results_convert() {
        assert_eq!(
            convert_command_result(plugins::CommandResult::None),
            AssistantCommandResult::None
        );
        assert_eq!(
            convert_command_result(plugins::CommandResult::InsertText("text".to_owned())),
            AssistantCommandResult::InsertText("text".to_owned())
        );
        assert_eq!(
            convert_command_result(plugins::CommandResult::Toast("toast".to_owned())),
            AssistantCommandResult::Toast("toast".to_owned())
        );
    }

    #[tokio::test]
    async fn command_args_over_4096_are_rejected_and_exact_limit_is_accepted() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        harness
            .install_plugin_package(interactive_v1_4_package(&interactive_v1_4_minimal()))
            .await
            .expect("install");
        let long = "中".repeat(4_097);
        let rejected = handle
            .run_assistant_command(
                "session-1".to_owned(),
                "helper".to_owned(),
                "mode".to_owned(),
                long,
            )
            .await
            .expect_err("over-long args");
        assert!(matches!(rejected, AssistantCommandError::ArgsTooLong));
        let accepted = handle
            .run_assistant_command(
                "session-1".to_owned(),
                "helper".to_owned(),
                "mode".to_owned(),
                "中".repeat(4_096),
            )
            .await
            .expect("exact limit");
        assert_eq!(accepted, AssistantCommandResult::Toast("done".to_owned()));
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn commands_list_run_and_follow_switches_and_busy_state() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let installed = harness
            .install_plugin_package(interactive_v1_4_package(&interactive_v1_4_minimal()))
            .await
            .expect("install");
        let plugin = installed.plugin().clone();
        let commands = handle.assistant_commands();
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].command(), "/helper:mode");
        assert_eq!(commands[0].short_name(), "helper");
        assert_eq!(commands[0].name(), "mode");
        assert_eq!(commands[0].label(), "Mode");
        assert_eq!(commands[0].description(), "Switch mode");
        assert_eq!(commands[0].plugin_name(), "Example Assistant");
        assert_eq!(commands[0].plugin(), &plugin);

        let result = handle
            .run_assistant_command(
                "session-1".to_owned(),
                "helper".to_owned(),
                "mode".to_owned(),
                "args".to_owned(),
            )
            .await
            .expect("run command");
        assert_eq!(result, AssistantCommandResult::Toast("done".to_owned()));

        let missing = handle
            .run_assistant_command(
                "session-1".to_owned(),
                "helper".to_owned(),
                "missing".to_owned(),
                String::new(),
            )
            .await
            .expect_err("missing command");
        assert!(matches!(missing, AssistantCommandError::Unavailable));

        let canvas = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas");
        let symbol = SymbolId::parse("shot").expect("symbol");
        handle
            .test_reserve_running_action(&plugin, installed.generation(), &canvas, &symbol)
            .expect("reserve action");
        let busy = handle
            .run_assistant_command(
                "session-1".to_owned(),
                "helper".to_owned(),
                "mode".to_owned(),
                String::new(),
            )
            .await
            .expect_err("busy command");
        assert!(busy.is_busy());
        handle
            .test_release_running_action(&plugin, &canvas, &symbol)
            .expect("release action");

        handle
            .set_plugin_assistant_contribution(
                &plugin,
                AssistantContribution::Commands,
                false,
            )
            .await
            .expect("disable commands");
        assert!(handle.assistant_commands().is_empty());
        let disabled = handle
            .run_assistant_command(
                "session-1".to_owned(),
                "helper".to_owned(),
                "mode".to_owned(),
                String::new(),
            )
            .await
            .expect_err("disabled command");
        assert!(matches!(disabled, AssistantCommandError::Unavailable));
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn disabling_plugin_hides_commands() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let installed = harness
            .install_plugin_package(interactive_v1_4_package(&interactive_v1_4_minimal()))
            .await
            .expect("install");
        let plugin = installed.plugin().clone();
        assert_eq!(handle.assistant_commands().len(), 1);
        let generation = handle.plugin_inventory().expect("inventory").generation();
        handle
            .set_plugin_enabled(PluginEnableRequest::new(plugin, generation, false))
            .await
            .expect("disable plugin");
        assert!(handle.assistant_commands().is_empty());
        let hidden = handle
            .run_assistant_command(
                "session-1".to_owned(),
                "helper".to_owned(),
                "mode".to_owned(),
                String::new(),
            )
            .await
            .expect_err("hidden command");
        assert!(matches!(hidden, AssistantCommandError::Unavailable));
        harness.shutdown().await.expect("shutdown");
    }
}
