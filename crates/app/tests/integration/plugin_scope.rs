#![cfg(feature = "test-support")]

use crate::common;

use app::{
    AppHandle, CancellationToken, InstalledPlugin, PluginInstallRequest, PluginInventory,
    PluginNodeAction, PluginNodeActionRequest, ProjectLocation, SymbolCategory, SymbolId,
    WorkspacePath,
};
use plugins::test_support;

const EN_LOCALE: &str = r#"{
    "title": "Example",
    "description": "A plugin",
    "action.run": "Run plugin",
    "example.running": "Running",
    "running": "Running",
    "heading": "Heading",
    "text": "Text",
    "badge": "Badge",
    "callout": "Callout",
    "button": "Button",
    "switch": "Switch",
    "input": "Input",
    "placeholder": "Placeholder",
    "progress": "Progress",
    "divider": "Divider"
}"#;

fn manifest(
    id: &str,
    version: &str,
    settings_page: bool,
    node_actions: bool,
    node_grant: bool,
    node_types: &[&str],
) -> String {
    let mut text = format!(
        "schema_version = 1\nid = \"{id}\"\nname = \"Example Actions\"\nversion = \"{version}\"\nworld = \"interactive-plugin\"\nwit_version = \"1.0.0\"\n\n"
    );
    if node_grant {
        text.push_str(
            "[permissions]\nnetwork_origins = [\"https://captions.example.com\"]\nnode_read = true\nnode_status = true\n\n",
        );
    }
    text.push_str("[contributions]\n");
    text.push_str(&format!("settings_page = {settings_page}\n"));
    if node_actions {
        text.push_str(
            "\n[[contributions.node_actions]]\nid = \"run\"\nlabel_key = \"action.run\"\n",
        );
        let types = node_types
            .iter()
            .map(|media| format!("\"{media}\""))
            .collect::<Vec<_>>()
            .join(", ");
        text.push_str(&format!("node_types = [{types}]\n"));
    }
    text
}

fn package(
    id: &str,
    version: &str,
    settings_page: bool,
    node_actions: bool,
    node_grant: bool,
    node_types: &[&str],
    component: &[u8],
) -> Vec<u8> {
    let manifest = manifest(
        id,
        version,
        settings_page,
        node_actions,
        node_grant,
        node_types,
    );
    test_support::package(&manifest, component, &[("en", EN_LOCALE)])
}

fn action_package(id: &str, version: &str, node_types: &[&str], grant: bool) -> Vec<u8> {
    package(
        id,
        version,
        false,
        true,
        grant,
        node_types,
        &test_support::interactive_minimal(),
    )
}

fn settings_package(version: &str) -> Vec<u8> {
    package(
        "example.preferences",
        version,
        true,
        false,
        false,
        &[],
        &test_support::interactive_minimal(),
    )
}

async fn install_bytes(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    file_name: &str,
    bytes: &[u8],
) -> InstalledPlugin {
    let path = temp.path().join(file_name);
    std::fs::write(&path, bytes).expect("source package");
    let inspection = handle
        .inspect_plugin_package(path, "en".to_owned(), CancellationToken::new())
        .await
        .expect("inspect");
    handle
        .confirm_plugin_install(
            PluginInstallRequest::new(inspection.ticket().clone()).approve_permissions(),
            CancellationToken::new(),
        )
        .await
        .expect("install")
}

fn inventory(handle: &AppHandle) -> PluginInventory {
    handle.plugin_inventory().expect("inventory")
}

fn generation_node(handle: &AppHandle) -> (SymbolId, plugins::PluginMediaType) {
    let snapshot = handle.semantic_snapshot().expect("snapshot");
    let (row, media) = snapshot
        .symbols()
        .find_map(|row| {
            if row.category() != SymbolCategory::GenerationNode {
                return None;
            }
            Some((row, media_type_of(row.generation_kind()?)?))
        })
        .expect("generation node");
    (SymbolId::parse(row.address()).expect("symbol"), media)
}

fn media_type_of(kind: project_model::GenerationKind) -> Option<plugins::PluginMediaType> {
    match kind {
        project_model::GenerationKind::Image => Some(plugins::PluginMediaType::Image),
        project_model::GenerationKind::Video => Some(plugins::PluginMediaType::Video),
        project_model::GenerationKind::Audio => Some(plugins::PluginMediaType::Audio),
        project_model::GenerationKind::Text | _ => None,
    }
}

fn media_name(media: plugins::PluginMediaType) -> &'static str {
    match media {
        plugins::PluginMediaType::Image => "image",
        plugins::PluginMediaType::Video => "video",
        plugins::PluginMediaType::Audio => "audio",
    }
}

fn other_media(media: plugins::PluginMediaType) -> &'static str {
    match media {
        plugins::PluginMediaType::Image => "video",
        plugins::PluginMediaType::Video => "audio",
        plugins::PluginMediaType::Audio => "image",
    }
}

async fn open_canvas_revision(handle: &AppHandle, canvas: &WorkspacePath) -> app::FileRevision {
    handle
        .open_semantic_canvas(canvas)
        .await
        .expect("canvas")
        .revision()
        .clone()
}

async fn write_generation_node(handle: &AppHandle) {
    let path = WorkspacePath::parse("canvases/main/nodes/plugin_action.xml").expect("node path");
    let body = r#"<image-gen id="plugin_action" name="Plugin Action">
  <params provider="studio" model="image-preview" />
  <prompt>paint a plugin action node</prompt>
</image-gen>
"#;
    handle
        .write_project_file(&path, body, None)
        .await
        .expect("write generation node");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
}

#[tokio::test]
async fn project_switch_revokes_active_node_action_leases_and_clears_status() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let _ = common::create_semantic_project(&handle, &temp, "scope-a").await;
    write_generation_node(&handle).await;
    let (node, media) = generation_node(&handle);
    let canvas = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas");
    let revision = open_canvas_revision(&handle, &canvas).await;
    let installed = install_bytes(
        &handle,
        &temp,
        "scope-action.ofplugin",
        &action_package("example.actions", "1.0.0", &[media_name(media)], true),
    )
    .await;
    let request = PluginNodeActionRequest::new(
        installed.plugin().clone(),
        installed.generation(),
        "run".to_owned(),
        canvas.clone(),
        revision,
        node.clone(),
    );
    let task = handle
        .invoke_plugin_node_action(request, CancellationToken::new())
        .expect("invoke");
    let _ = common::create_semantic_project(&handle, &temp, "scope-b").await;
    let outcome = task.result().await;
    if let Err(error) = outcome {
        let code = error.code().as_str();
        assert!(code == "plugins.cancelled" || code == "plugins.stale_handle");
    }
    assert!(handle.plugin_node_statuses(&canvas, "en").is_empty());
    handle
        .open_project(ProjectLocation::new(temp.path().join("scope-a")))
        .await
        .expect("reopen");
    assert!(handle.plugin_node_statuses(&canvas, "en").is_empty());
    let actions = handle
        .plugin_node_actions(&node, "en")
        .expect("menu after reopen");
    assert!(actions.iter().any(|action| action.action() == "run"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn project_close_revokes_node_leases_without_events_after_shutdown() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let _ = common::create_semantic_project(&handle, &temp, "close-scope").await;
    write_generation_node(&handle).await;
    let (node, media) = generation_node(&handle);
    let canvas = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas");
    let revision = open_canvas_revision(&handle, &canvas).await;
    let installed = install_bytes(
        &handle,
        &temp,
        "close-action.ofplugin",
        &action_package("example.actions", "1.0.0", &[media_name(media)], true),
    )
    .await;
    let request = PluginNodeActionRequest::new(
        installed.plugin().clone(),
        installed.generation(),
        "run".to_owned(),
        canvas,
        revision,
        node,
    );
    let task = handle
        .invoke_plugin_node_action(request, CancellationToken::new())
        .expect("invoke");
    handle.close_project().await.expect("close project");
    let _ = task.result().await;
    let data = handle.storage_paths().data().to_path_buf();
    app.shutdown().await.expect("shutdown");
    let (mut restarted, restarted_handle) = common::start_app_at_data_directory(&temp, data).await;
    assert_eq!(inventory(&restarted_handle).plugins().len(), 1);
    restarted.shutdown().await.expect("restart shutdown");
}

#[tokio::test]
async fn v1_3_node_action_uses_source_prompt_host_services() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let _ = common::create_semantic_project(&handle, &temp, "prompt-write").await;
    write_generation_node(&handle).await;
    let (node, _media) = generation_node(&handle);
    let canvas = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas");
    let revision = open_canvas_revision(&handle, &canvas).await;
    let bytes = test_support::package(
        test_support::INTERACTIVE_V1_3_MANIFEST,
        &test_support::interactive_v1_3_minimal(),
        &[("en", test_support::INTERACTIVE_V1_3_LOCALE_EN)],
    );
    let installed = install_bytes(&handle, &temp, "enhance-v1_3.ofplugin", &bytes).await;
    let request = PluginNodeActionRequest::new(
        installed.plugin().clone(),
        installed.generation(),
        "enhance-image".to_owned(),
        canvas,
        revision,
        node,
    );
    let task = handle
        .invoke_plugin_node_action(request, CancellationToken::new())
        .expect("invoke");
    // The UI awaits the task on its own executor, where no Tokio runtime is entered.
    let (sender, receiver) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || sender.send(futures::executor::block_on(task.result())));
    let error = receiver
        .await
        .expect("action finishes outside the runtime")
        .expect_err("fixture writes a stale revision");
    assert_eq!(error.code().as_str(), "plugins.node_conflict");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn node_action_menu_requires_active_generation_node_read_grant_and_node_type() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let _ = common::create_semantic_project(&handle, &temp, "actions").await;
    write_generation_node(&handle).await;
    let (node, media) = generation_node(&handle);
    let canvas = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas");
    let revision = open_canvas_revision(&handle, &canvas).await;
    let settings = install_bytes(
        &handle,
        &temp,
        "settings-only.ofplugin",
        &settings_package("1.0.0"),
    )
    .await;
    let ungranted = install_bytes(
        &handle,
        &temp,
        "ungranted.ofplugin",
        &action_package("example.nogrant", "1.0.0", &[media_name(media)], false),
    )
    .await;
    let permitted = install_bytes(
        &handle,
        &temp,
        "permitted.ofplugin",
        &action_package("example.actions", "1.0.0", &[media_name(media)], true),
    )
    .await;
    let mismatched = install_bytes(
        &handle,
        &temp,
        "mismatched.ofplugin",
        &action_package("example.video", "1.0.0", &[other_media(media)], true),
    )
    .await;
    let actions: Vec<PluginNodeAction> = handle.plugin_node_actions(&node, "en").expect("menu");
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].plugin(), permitted.plugin());
    assert_eq!(actions[0].action(), "run");
    assert_eq!(actions[0].generation(), permitted.generation());
    assert_eq!(actions[0].destinations().len(), 1);
    assert_eq!(
        actions[0].destinations().first().map(String::as_str),
        Some("https://captions.example.com")
    );
    assert!(
        actions
            .iter()
            .all(|action| action.plugin() != settings.plugin())
    );
    assert!(
        actions
            .iter()
            .all(|action| action.plugin() != ungranted.plugin())
    );
    assert!(
        actions
            .iter()
            .all(|action| action.plugin() != mismatched.plugin())
    );
    let stale = PluginNodeActionRequest::new(
        permitted.plugin().clone(),
        settings.generation(),
        "run".to_owned(),
        canvas,
        revision,
        node,
    );
    let task = handle
        .invoke_plugin_node_action(stale, CancellationToken::new())
        .expect("task");
    let error = task.result().await.expect_err("stale generation");
    assert_eq!(error.code().as_str(), "plugins.stale_handle");
    app.shutdown().await.expect("shutdown");
}
