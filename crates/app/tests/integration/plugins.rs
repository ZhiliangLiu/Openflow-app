#![cfg(feature = "test-support")]

use crate::common;

#[cfg(unix)]
use std::path::Path;

use app::{
    AppHandle, CancellationToken, CredentialKey, InstalledPlugin, PluginEnableRequest,
    PluginGeneration, PluginId, PluginInstallRequest, PluginInventory, PluginRevokeRequest,
    PluginSettingsEvent, PluginSettingsQuery, PluginUninstallRequest, SymbolCategory, SymbolId,
};
use plugins::test_support;

const EN_LOCALE: &str = r#"{
    "title": "Example",
    "name": "Example",
    "description": "A plugin",
    "commit": "Apply",
    "toggle": "Enabled",
    "value": "Value",
    "action.run": "Run plugin",
    "example.running": "Running",
    "running": "Running",
    "example.title": "Example",
    "example.commit": "Apply",
    "example.action.run": "Run plugin",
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
    name: &str,
    version: &str,
    settings_page: bool,
    node_actions: bool,
    node_grant: bool,
    node_types: &[&str],
) -> String {
    let mut text = format!(
        "schema_version = 1\nid = \"{id}\"\nname = \"{name}\"\nversion = \"{version}\"\nworld = \"interactive-plugin\"\nwit_version = \"1.0.0\"\n\n"
    );
    if node_grant {
        text.push_str("[permissions]\nnode_read = true\nnode_status = true\n\n");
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
    if settings_page {
        text.push_str("\n[config.fields.compact]\ntype = \"boolean\"\ndefault = false\n");
    }
    text
}

#[expect(
    clippy::too_many_arguments,
    reason = "the fixture builder mirrors the manifest fields under test"
)]
fn package(
    id: &str,
    name: &str,
    version: &str,
    settings_page: bool,
    node_actions: bool,
    node_grant: bool,
    node_types: &[&str],
    component: &[u8],
) -> Vec<u8> {
    let manifest = manifest(
        id,
        name,
        version,
        settings_page,
        node_actions,
        node_grant,
        node_types,
    );
    test_support::package(&manifest, component, &[("en", EN_LOCALE)])
}

fn settings_package(version: &str) -> Vec<u8> {
    package(
        "example.preferences",
        "Example Preferences",
        version,
        true,
        false,
        false,
        &[],
        &test_support::interactive_minimal(),
    )
}

fn action_package(id: &str, version: &str, node_types: &[&str], grant: bool) -> Vec<u8> {
    package(
        id,
        "Example Actions",
        version,
        false,
        true,
        grant,
        node_types,
        &test_support::interactive_minimal(),
    )
}

fn activation_trap_upgrade_package(id: &str, version: &str, node_types: &[&str]) -> Vec<u8> {
    let manifest = format!(
        "schema_version = 1\nid = \"{id}\"\nname = \"Example Actions\"\nversion = \"{version}\"\nworld = \"interactive-plugin\"\nwit_version = \"1.0.0\"\n\n[permissions]\nnode_read = true\nnode_status = true\n\n[contributions]\nsettings_page = false\n\n[[contributions.node_actions]]\nid = \"run\"\nlabel_key = \"action.run\"\nnode_types = [\"{}\" ]\n\n[config.fields.activateTrap]\ntype = \"boolean\"\ndefault = true\n",
        node_types.join("\", \"")
    );
    test_support::package(
        &manifest,
        &test_support::interactive_limits(),
        &[("en", EN_LOCALE)],
    )
}

fn trapping_settings_action_package(id: &str, version: &str, node_types: &[&str]) -> Vec<u8> {
    let manifest = format!(
        "schema_version = 1\nid = \"{id}\"\nname = \"Example Failures\"\nversion = \"{version}\"\nworld = \"interactive-plugin\"\nwit_version = \"1.0.0\"\n\n[permissions]\nnode_read = true\nnode_status = true\n\n[contributions]\nsettings_page = true\n\n[[contributions.node_actions]]\nid = \"run\"\nlabel_key = \"action.run\"\nnode_types = [\"{}\" ]\n\n[config.fields.mode]\ntype = \"string\"\ndefault = \"trap\"\n",
        node_types.join("\", \"")
    );
    test_support::package(
        &manifest,
        &test_support::interactive_limits(),
        &[("en", EN_LOCALE)],
    )
}

async fn install_result(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    file_name: &str,
    bytes: &[u8],
) -> Result<InstalledPlugin, app::AppError> {
    let path = temp.path().join(file_name);
    std::fs::write(&path, bytes).expect("source package");
    let inspection = handle
        .inspect_plugin_package(path, "en".to_owned(), CancellationToken::new())
        .await?;
    handle
        .confirm_plugin_install(
            PluginInstallRequest::new(inspection.ticket().clone()).approve_permissions(),
            CancellationToken::new(),
        )
        .await
}

async fn install_bytes(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    file_name: &str,
    bytes: &[u8],
) -> InstalledPlugin {
    install_result(handle, temp, file_name, bytes)
        .await
        .expect("install")
}

async fn write_generation_node(handle: &AppHandle) {
    let path = app::WorkspacePath::parse("canvases/main/nodes/plugin_action.xml").expect("node path");
    let epoch = handle.project_epoch().expect("epoch");
    let body = r#"<image-gen id="plugin_action" name="Plugin Action">
  <params provider="studio" model="image-preview" />
  <prompt>paint a plugin action node</prompt>
</image-gen>
"#;
    handle
        .commit_project_edit(
            app::ProjectTransaction::new(epoch).with_patch(app::ProjectPatch::write(
                path,
                body.as_bytes().to_vec(),
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("write generation node");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
}

fn inventory(handle: &AppHandle) -> PluginInventory {
    handle.plugin_inventory().expect("inventory")
}

fn installed<'a>(inventory: &'a PluginInventory, id: &str) -> &'a InstalledPlugin {
    inventory
        .plugins()
        .iter()
        .find(|plugin| plugin.plugin().as_str() == id)
        .expect("installed plugin")
}

fn generation_of(handle: &AppHandle, id: &str) -> PluginGeneration {
    installed(&inventory(handle), id).generation()
}

fn plugin_id(id: &str) -> PluginId {
    PluginId::parse(id).expect("plugin id")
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

fn first_settings_event(
    tree: &plugins::UiTree,
) -> (plugins::UiId, plugins::UiEventKind, plugins::UiEventValue) {
    fn walk(
        node: &plugins::UiNode,
    ) -> Option<(plugins::UiId, plugins::UiEventKind, plugins::UiEventValue)> {
        match node.content() {
            plugins::UiContent::TextInput { value, .. } => Some((
                node.id().clone(),
                plugins::UiEventKind::Commit,
                plugins::UiEventValue::Text(value.clone()),
            )),
            plugins::UiContent::Switch { value, .. } => Some((
                node.id().clone(),
                plugins::UiEventKind::Commit,
                plugins::UiEventValue::Bool(*value),
            )),
            plugins::UiContent::Column { children, .. }
            | plugins::UiContent::Row { children, .. } => children.iter().find_map(walk),
            _ => None,
        }
    }
    walk(tree.root()).expect("committable component")
}

#[tokio::test]
async fn post_confirmation_package_replacement_installs_the_confirmed_snapshot() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let package_a = settings_package("1.0.0");
    let source = temp.path().join("candidate.ofplugin");
    std::fs::write(&source, &package_a).expect("source");
    let inspection = handle
        .inspect_plugin_package(source.clone(), "en".to_owned(), CancellationToken::new())
        .await
        .expect("inspect");
    let digest_a = inspection.digest().clone();
    let package_b = settings_package("1.1.0");
    std::fs::write(&source, &package_b).expect("replace");
    let installed_a = handle
        .confirm_plugin_install(
            PluginInstallRequest::new(inspection.ticket().clone()).approve_permissions(),
            CancellationToken::new(),
        )
        .await
        .expect("install confirmed snapshot");
    assert_eq!(installed_a.digest(), &digest_a);
    assert_eq!(installed_a.version().to_string(), "1.0.0");
    let stored = std::fs::read(
        handle
            .storage_paths()
            .data()
            .join("plugins/packages/example.preferences")
            .join(format!("{}.ofplugin", digest_a.to_hex())),
    )
    .expect("stored package");
    assert_eq!(stored, package_a);
    let reused = handle
        .confirm_plugin_install(
            PluginInstallRequest::new(inspection.ticket().clone()).approve_permissions(),
            CancellationToken::new(),
        )
        .await
        .expect_err("single use ticket");
    assert_eq!(reused.code().as_str(), "plugins.stale_handle");
    let inspection_b = handle
        .inspect_plugin_package(source, "en".to_owned(), CancellationToken::new())
        .await
        .expect("inspect replacement");
    assert_eq!(
        inspection_b
            .replaces()
            .map(|version| version.to_string())
            .as_deref(),
        Some("1.0.0")
    );
    assert!(inspection_b.digest_changed());
    let installed_b = install_bytes(&handle, &temp, "replacement.ofplugin", &package_b).await;
    assert_eq!(installed_b.version().to_string(), "1.1.0");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn failed_upgrade_activation_preserves_previous_generation_config_and_leases() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let _ = common::create_semantic_project(&handle, &temp, "upgrade").await;
    write_generation_node(&handle).await;
    let (node, media) = generation_node(&handle);
    let version_one = action_package("example.actions", "1.0.0", &[media_name(media)], true);
    let installed = install_bytes(&handle, &temp, "v1.ofplugin", &version_one).await;
    let registry_before =
        std::fs::read(handle.storage_paths().data().join("plugins/registry.json"))
            .expect("registry");
    let config_directory = handle
        .storage_paths()
        .data()
        .join("plugins/config/example.actions");
    std::fs::create_dir_all(&config_directory).expect("config directory");
    let config_path = config_directory.join(format!("{}.json", installed.digest().to_hex()));
    std::fs::write(&config_path, "{\"future\":\"x\"}").expect("config");
    let config_before = std::fs::read(&config_path).expect("config before");
    let generation_before = installed.generation();
    let trap = activation_trap_upgrade_package("example.actions", "2.0.0", &[media_name(media)]);
    let failed = install_result(&handle, &temp, "v2.ofplugin", &trap)
        .await
        .expect_err("upgrade must fail");
    assert_eq!(failed.code().as_str(), "plugins.trap");
    let after = std::fs::read(handle.storage_paths().data().join("plugins/registry.json"))
        .expect("registry after");
    assert_eq!(registry_before, after);
    assert_eq!(
        std::fs::read(&config_path).expect("config after"),
        config_before
    );
    assert_eq!(generation_of(&handle, "example.actions"), generation_before);
    let actions = handle
        .plugin_node_actions(&node, "en")
        .expect("node actions");
    assert!(actions.iter().any(|action| action.action() == "run"));
    assert!(
        handle
            .plugin_node_statuses(
                &app::WorkspacePath::parse("canvases/main/canvas.json").expect("canvas"),
                "en"
            )
            .is_empty()
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn plugin_operations_leave_global_settings_and_unknown_fields_untouched() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let settings_path = handle.storage_paths().data().join("settings.json");
    let seeded = "{\"nodeConfigs\":{\"a\":{}},\"toolConfigs\":{},\"extConfigs\":{},\"pluginInstalledAt\":{\"node:a\":5},\"disabledSkills\":[],\"settings\":{\"general\":{\"nodeMenu\":{\"hidden\":true}}},\"futureRootKey\":{\"x\":1}}\n";
    std::fs::write(&settings_path, seeded).expect("settings seed");
    let before = std::fs::read(&settings_path).expect("settings before");
    install_bytes(
        &handle,
        &temp,
        "settings.ofplugin",
        &action_package("example.actions", "1.0.0", &["image"], true),
    )
    .await;
    let id = plugin_id("example.actions");
    let generation = inventory(&handle).generation();
    handle
        .set_plugin_enabled(PluginEnableRequest::new(id.clone(), generation, false))
        .await
        .expect("disable");
    let generation = inventory(&handle).generation();
    handle
        .set_plugin_enabled(PluginEnableRequest::new(id.clone(), generation, true))
        .await
        .expect("enable");
    let generation = inventory(&handle).generation();
    handle
        .revoke_plugin_grants(PluginRevokeRequest::new(id.clone(), generation))
        .await
        .expect("revoke");
    let generation = inventory(&handle).generation();
    handle
        .uninstall_plugin(PluginUninstallRequest::new(id.clone(), generation))
        .await
        .expect("uninstall");
    let target = handle
        .plugin_deletion_target(&id)
        .await
        .expect("deletion target");
    handle
        .delete_plugin_data(target.confirmed_by_user())
        .await
        .expect("delete");
    let after = std::fs::read(&settings_path).expect("settings after");
    assert_eq!(before, after);
    app.shutdown().await.expect("shutdown");
}

#[cfg(unix)]
#[tokio::test]
async fn legacy_plugin_inventory_is_read_only_and_honors_disabled_markers() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempfile::tempdir().expect("temp");
    let data = temp.path().join("data");
    for directory in ["nodes", "tools", "ext"] {
        std::fs::create_dir_all(data.join(directory)).expect("legacy directory");
    }
    std::fs::write(data.join("canvases/main/nodes/alpha.umd.js"), b"alpha").expect("alpha");
    std::fs::write(data.join("canvases/main/nodes/alpha.disabled"), b"").expect("alpha disabled");
    std::fs::write(data.join("canvases/main/nodes/beta.umd.js"), b"beta").expect("beta");
    let unreadable = data.join("canvases/main/nodes/hidden.umd.js");
    std::fs::write(&unreadable, b"hidden").expect("hidden");
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000))
        .expect("permissions");
    std::fs::write(data.join("tools/t.tool.js"), b"tool").expect("tool");
    std::fs::write(data.join("ext/x.ext.js"), b"ext").expect("ext");
    std::fs::write(data.join("ext/ext-y.umd.js"), b"ext-y").expect("ext-y");
    std::os::unix::fs::symlink(
        data.join("canvases/main/nodes/alpha.umd.js"),
        data.join("canvases/main/nodes/link.umd.js"),
    )
    .expect("symlink");
    std::fs::create_dir_all(data.join("canvases/main/nodes/dir.umd.js")).expect("directory");
    std::fs::write(
        data.join("settings.json"),
        "{\"pluginInstalledAt\":{\"node:alpha\":111,\"tool:t\":222}}\n",
    )
    .expect("settings");
    let before = legacy_snapshot(&data);
    let (mut app, handle) = common::start_app_at_data_directory(&temp, data.clone()).await;
    let entries = handle
        .legacy_plugin_inventory()
        .await
        .expect("legacy inventory");
    let alpha = entries
        .iter()
        .find(|entry| entry.name() == "alpha")
        .expect("alpha");
    assert!(!alpha.enabled());
    assert_eq!(alpha.installed_at_ms(), Some(111));
    assert_eq!(alpha.error_code(), "plugins.legacy_unsupported");
    assert!(
        entries
            .iter()
            .any(|entry| entry.name() == "beta" && entry.enabled())
    );
    assert!(entries.iter().any(|entry| entry.name() == "t"));
    assert!(entries.iter().any(|entry| entry.name() == "x"));
    assert!(entries.iter().any(|entry| entry.name() == "y"));
    assert!(
        entries
            .iter()
            .all(|entry| entry.name() != "hidden" || entry.enabled())
    );
    assert!(entries.iter().all(|entry| entry.name() != "link"));
    assert!(entries.iter().all(|entry| entry.name() != "dir"));
    assert_eq!(before, legacy_snapshot(&data));
    app.shutdown().await.expect("shutdown");
}

#[cfg(unix)]
fn legacy_snapshot(data: &Path) -> Vec<(String, Vec<u8>, u64, Option<std::time::SystemTime>)> {
    let mut snapshot = Vec::new();
    for directory in ["nodes", "tools", "ext"] {
        let path = data.join(directory);
        let Ok(entries) = std::fs::read_dir(&path) else {
            continue;
        };
        for entry in entries {
            let entry = entry.expect("entry");
            let metadata = entry.metadata().expect("metadata");
            if !metadata.is_file() {
                continue;
            }
            let bytes = std::fs::read(entry.path()).unwrap_or_default();
            snapshot.push((
                entry.path().display().to_string(),
                bytes,
                metadata.len(),
                metadata.modified().ok(),
            ));
        }
    }
    snapshot.sort_by(|left, right| left.0.cmp(&right.0));
    snapshot
}

#[tokio::test]
async fn install_grants_and_package_bytes_persist_in_temporary_data_directory() {
    let temp = tempfile::tempdir().expect("temp");
    let credentials = std::sync::Arc::new(common::MemoryCredentials::default());
    let (mut app, handle) = common::start_app_with_credentials(&temp, credentials.clone()).await;
    let bytes = settings_package("1.0.0");
    let installed_plugin = install_bytes(&handle, &temp, "persist.ofplugin", &bytes).await;
    let data = handle.storage_paths().data().to_path_buf();
    let registry_text =
        std::fs::read_to_string(data.join("plugins/registry.json")).expect("registry");
    let registry: serde_json::Value = serde_json::from_str(&registry_text).expect("registry json");
    assert_eq!(registry["schema_version"], serde_json::Value::from(1));
    let entry = &registry["plugins"][0];
    assert_eq!(entry["id"], serde_json::Value::from("example.preferences"));
    assert_eq!(
        entry["active_digest"],
        serde_json::Value::from(installed_plugin.digest().to_hex())
    );
    assert_eq!(entry["version"], serde_json::Value::from("1.0.0"));
    assert_eq!(entry["enabled"], serde_json::Value::from(true));
    assert_eq!(
        entry["approved_permissions"]["node_read"],
        serde_json::Value::from(false)
    );
    assert_eq!(entry["config_bound"], serde_json::Value::from(false));
    let package_path = data
        .join("plugins/packages/example.preferences")
        .join(format!("{}.ofplugin", installed_plugin.digest().to_hex()));
    assert_eq!(std::fs::read(package_path).expect("package"), bytes);
    assert!(
        !data
            .join("plugins/config/example.preferences")
            .join(format!("{}.json", installed_plugin.digest().to_hex()))
            .exists()
    );
    let key = CredentialKey::plugin("example.preferences", "settings", "default").expect("key");
    assert!(credentials.value(key.as_str()).is_none());
    app.shutdown().await.expect("shutdown");
    let (mut restarted, restarted_handle) =
        common::start_app_at_data_directory(&temp, data.clone()).await;
    let inventory = inventory(&restarted_handle);
    let plugin = installed(&inventory, "example.preferences");
    assert!(plugin.enabled());
    assert_eq!(plugin.digest(), installed_plugin.digest());
    assert_eq!(plugin.version().to_string(), "1.0.0");
    restarted.shutdown().await.expect("restart shutdown");
}

#[tokio::test]
async fn revoked_plugin_requires_reinstall_confirmation_before_enable() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let bytes = action_package("example.actions", "1.0.0", &["image"], true);
    let installed = install_bytes(&handle, &temp, "revoke.ofplugin", &bytes).await;
    let id = installed.plugin().clone();
    let revoked = handle
        .revoke_plugin_grants(PluginRevokeRequest::new(
            id.clone(),
            inventory(&handle).generation(),
        ))
        .await
        .expect("revoke");
    assert!(revoked.permissions().is_empty());
    let enabled = handle
        .set_plugin_enabled(PluginEnableRequest::new(
            id.clone(),
            inventory(&handle).generation(),
            true,
        ))
        .await
        .expect_err("revoked plugin cannot enable");
    assert_eq!(enabled.code().as_str(), "plugins.permission_denied");
    let reinstalled = install_bytes(&handle, &temp, "revoke-again.ofplugin", &bytes).await;
    assert!(!reinstalled.permissions().is_empty());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn uninstall_retains_data_and_permanent_delete_requires_stale_checked_approval() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let bytes = settings_package("1.0.0");
    let installed = install_bytes(&handle, &temp, "retain.ofplugin", &bytes).await;
    let id = installed.plugin().clone();
    let data = handle.storage_paths().data().to_path_buf();
    let package_directory = data.join("plugins/packages/example.preferences");
    let package_path = package_directory.join(format!("{}.ofplugin", installed.digest().to_hex()));
    let config_directory = data.join("plugins/config/example.preferences");
    std::fs::create_dir_all(&config_directory).expect("config directory");
    let config_path = config_directory.join(format!("{}.json", installed.digest().to_hex()));
    std::fs::write(&config_path, "{\"compact\":true}").expect("config");
    handle
        .uninstall_plugin(PluginUninstallRequest::new(
            id.clone(),
            inventory(&handle).generation(),
        ))
        .await
        .expect("uninstall");
    assert!(config_path.exists());
    assert!(package_path.exists());
    app.shutdown().await.expect("shutdown after uninstall");
    let (mut app, handle) = common::start_app_at_data_directory(&temp, data.clone()).await;
    assert!(config_path.exists());
    assert!(package_path.exists());
    assert!(inventory(&handle).plugins().is_empty());
    let reinstall_source = temp.path().join("retain-again.ofplugin");
    std::fs::write(&reinstall_source, &bytes).expect("source");
    let inspection = handle
        .inspect_plugin_package(reinstall_source, "en".to_owned(), CancellationToken::new())
        .await
        .expect("inspect");
    assert!(inspection.retained_config());
    let reinstalled = handle
        .confirm_plugin_install(
            PluginInstallRequest::new(inspection.ticket().clone())
                .approve_permissions()
                .rebind_retained_config(true),
            CancellationToken::new(),
        )
        .await
        .expect("reinstall");
    assert_eq!(reinstalled.version().to_string(), "1.0.0");
    handle
        .uninstall_plugin(PluginUninstallRequest::new(
            id.clone(),
            inventory(&handle).generation(),
        ))
        .await
        .expect("uninstall again");
    let target = handle.plugin_deletion_target(&id).await.expect("target");
    assert!(!target.packages().is_empty());
    let extra_package = package_directory.join(format!("{}.ofplugin", "0".repeat(64)));
    std::fs::write(&extra_package, b"unexpected").expect("extra package");
    let stale = handle
        .delete_plugin_data(target.confirmed_by_user())
        .await
        .expect_err("stale deletion approval");
    assert_eq!(stale.code().as_str(), "plugins.stale_handle");
    assert!(extra_package.exists());
    let target = handle
        .plugin_deletion_target(&id)
        .await
        .expect("refreshed target");
    handle
        .delete_plugin_data(target.confirmed_by_user())
        .await
        .expect("delete");
    assert!(!config_path.exists());
    assert!(!package_path.exists());
    assert!(!extra_package.exists());
    app.shutdown().await.expect("shutdown");
    let (mut restarted, restarted_handle) =
        common::start_app_at_data_directory(&temp, data.clone()).await;
    assert!(inventory(&restarted_handle).plugins().is_empty());
    let target = restarted_handle
        .plugin_deletion_target(&id)
        .await
        .expect("idempotent target");
    restarted_handle
        .delete_plugin_data(target.confirmed_by_user())
        .await
        .expect("idempotent delete");
    restarted.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn settings_page_rejects_stale_revisions_and_keeps_last_tree() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let installed = install_bytes(
        &handle,
        &temp,
        "settings-page.ofplugin",
        &settings_package("1.0.0"),
    )
    .await;
    let query = PluginSettingsQuery::new(
        installed.plugin().clone(),
        installed.generation(),
        "en".to_owned(),
    );
    let view = handle
        .plugin_settings_view(query.clone(), CancellationToken::new())
        .await
        .expect("view");
    assert_eq!(view.revision(), 1);
    assert_eq!(view.locale(), "en");
    assert_eq!(view.text("title"), Some("Example"));
    let (id, kind, value) = first_settings_event(view.tree());
    let stale = handle
        .plugin_settings_event(
            PluginSettingsEvent::new(
                installed.plugin().clone(),
                installed.generation(),
                0,
                plugins::UiEvent::new(0, id.clone(), kind, value.clone()),
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("stale revision");
    assert_eq!(stale.code().as_str(), "plugins.stale_handle");
    let event = PluginSettingsEvent::new(
        installed.plugin().clone(),
        installed.generation(),
        1,
        plugins::UiEvent::new(1, id, kind, value),
    );
    let (first, second) = tokio::join!(
        handle.plugin_settings_event(event.clone(), CancellationToken::new()),
        handle.plugin_settings_event(event, CancellationToken::new())
    );
    let (updated, repeated) = match (first, second) {
        (Ok(updated), Err(repeated)) | (Err(repeated), Ok(updated)) => (updated, repeated),
        _ => panic!("exactly one concurrent settings event must win"),
    };
    assert_eq!(updated.revision(), 2);
    assert_eq!(repeated.code().as_str(), "plugins.stale_handle");
    let latest = handle
        .plugin_settings_view(query, CancellationToken::new())
        .await
        .expect("cached view");
    assert_eq!(latest.revision(), 2);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn latched_fault_is_surfaced_and_hides_node_actions() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let _ = common::create_semantic_project(&handle, &temp, "faults").await;
    write_generation_node(&handle).await;
    let (node, media) = generation_node(&handle);
    let package = trapping_settings_action_package("example.faults", "1.0.0", &[media_name(media)]);
    let record = install_bytes(&handle, &temp, "faults.ofplugin", &package).await;
    assert!(matches!(record.status(), app::PluginRuntimeStatus::Active));
    let actions = handle
        .plugin_node_actions(&node, "en")
        .expect("node actions");
    assert!(actions.iter().any(|action| action.action() == "run"));
    let query = PluginSettingsQuery::new(
        record.plugin().clone(),
        record.generation(),
        "en".to_owned(),
    );
    for _ in 0..3 {
        let error = handle
            .plugin_settings_view(query.clone(), CancellationToken::new())
            .await
            .expect_err("settings render traps");
        assert_eq!(error.code().as_str(), "plugins.trap");
    }
    let inventory = inventory(&handle);
    assert!(matches!(
        installed(&inventory, "example.faults").status(),
        app::PluginRuntimeStatus::Faulted { .. }
    ));
    assert!(
        handle
            .plugin_node_actions(&node, "en")
            .expect("node actions")
            .is_empty()
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn test_support_harness_installs_named_plugin_fixtures() {
    let harness = app::test_support::TestAppHarness::start()
        .await
        .expect("harness");
    let settings = harness
        .install_plugin_fixture("example.preferences")
        .await
        .expect("settings fixture");
    assert_eq!(settings.plugin().as_str(), "example.preferences");
    assert!(settings.settings_page());
    let captions = harness
        .install_plugin_fixture("example.captions")
        .await
        .expect("captions fixture");
    assert_eq!(captions.plugin().as_str(), "example.captions");
    assert_eq!(captions.node_action_count(), 1);
    assert!(
        captions
            .permissions()
            .iter()
            .any(|permission| permission == "node_status")
    );
    assert!(
        captions
            .permissions()
            .iter()
            .any(|permission| permission.contains("https://captions.example.com"))
    );
    let missing = harness
        .install_plugin_fixture("example.unknown")
        .await
        .expect_err("unknown fixture");
    assert_eq!(missing.code().as_str(), "app.not_found");
}
