use crate::common;

use app::{ConnectorSettingsCommand, McpServerInput, McpTransportInput};

#[tokio::test]
async fn typed_connector_commands_upsert_toggle_and_remove() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let snapshot = handle.connector_settings().await.expect("settings");
    let revision = snapshot.revision().clone();
    let added = handle
        .apply_connector_command(
            revision,
            ConnectorSettingsCommand::UpsertMcpServer {
                server: McpServerInput::new(
                    "filesystem",
                    McpTransportInput::stdio("echo", vec!["hello".into()], vec![], None),
                ),
            },
        )
        .await
        .expect("add server");
    assert_eq!(added.view().mcp_servers.len(), 1);
    let server = &added.view().mcp_servers[0];
    assert_eq!(server.name, "filesystem");
    assert!(server.enabled);
    let id = app::mcp_server_id_from_host(&server.id).expect("server id");
    let disabled = handle
        .apply_connector_command(
            added.revision().clone(),
            ConnectorSettingsCommand::SetMcpServerEnabled {
                server: id,
                enabled: false,
            },
        )
        .await
        .expect("disable server");
    assert!(!disabled.view().mcp_servers[0].enabled);
    let removed = handle
        .apply_connector_command(
            disabled.revision().clone(),
            ConnectorSettingsCommand::RemoveMcpServer { server: id },
        )
        .await
        .expect("remove server");
    assert!(removed.view().mcp_servers.is_empty());
    let stale = handle
        .apply_connector_command(
            added.revision().clone(),
            ConnectorSettingsCommand::RemoveMcpServer { server: id },
        )
        .await;
    assert_eq!(
        stale.expect_err("stale revision").code().as_str(),
        "app.conflict"
    );
}
