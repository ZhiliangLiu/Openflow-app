use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use serde_json::Value;
use workspace::ProjectRegistry;
use workspace::SettingsChange;
use workspace::SettingsStore;
use workspace::WorkspaceError;
use workspace::WorkspaceRoot;

async fn fixture_store() -> (tempfile::TempDir, SettingsStore) {
    let directory = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        directory.path().join("settings.json"),
        include_bytes!("../fixtures/legacy-settings.json"),
    )
    .expect("fixture");
    let store = SettingsStore::open(directory.path()).await.expect("store");
    (directory, store)
}

#[tokio::test]
async fn revision_changes_after_set() {
    let (_directory, store) = fixture_store().await;
    let before = store.revision();
    store
        .set(
            &["settings", "ui", "theme"],
            Value::String("light".to_owned()),
        )
        .await
        .expect("set");
    assert_ne!(store.revision(), before);
}

#[tokio::test]
async fn set_if_with_stale_revision_conflicts_without_writing() {
    let (_directory, store) = fixture_store().await;
    let stale = store.revision();
    store
        .set(
            &["settings", "ui", "theme"],
            Value::String("light".to_owned()),
        )
        .await
        .expect("first set");
    assert!(matches!(
        store
            .set_if(
                &stale,
                &["settings", "ui", "lang"],
                Value::String("zh".to_owned())
            )
            .await,
        Err(WorkspaceError::Conflict)
    ));
    assert!(store.snapshot()["settings"]["ui"]["lang"].is_null());
}

#[tokio::test]
async fn set_if_with_current_revision_writes() {
    let (_directory, store) = fixture_store().await;
    let current = store.revision();
    store
        .set_if(
            &current,
            &["settings", "ui", "theme"],
            Value::String("dark".to_owned()),
        )
        .await
        .expect("conditional set");
    assert_eq!(store.snapshot()["settings"]["ui"]["theme"], "dark");
}

#[tokio::test]
async fn external_edit_emits_reloaded() {
    let (directory, store) = fixture_store().await;
    let mut watcher = store.watch().await.expect("watcher");
    let path = directory.path().join("settings.json");
    let mut value: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
    value["settings"]["ui"]["theme"] = Value::String("external".to_owned());
    std::fs::write(&path, serde_json::to_vec(&value).expect("json")).expect("write");
    let change = tokio::time::timeout(Duration::from_secs(3), watcher.next())
        .await
        .expect("reload")
        .expect("change");
    assert!(matches!(change, SettingsChange::Reloaded(_)));
    assert_eq!(store.snapshot()["settings"]["ui"]["theme"], "external");
}

#[tokio::test]
async fn corrupt_external_edit_emits_reload_failed_and_keeps_cache() {
    let (directory, store) = fixture_store().await;
    let before = store.snapshot();
    let mut watcher = store.watch().await.expect("watcher");
    let path = directory.path().join("settings.json");
    std::fs::write(&path, b"{broken").expect("write");
    let change = tokio::time::timeout(Duration::from_secs(3), watcher.next())
        .await
        .expect("reload")
        .expect("change");
    assert!(matches!(change, SettingsChange::ReloadFailed(_)));
    assert_eq!(store.snapshot(), before);
    assert_eq!(std::fs::read(path).expect("read"), b"{broken");
}

#[tokio::test]
async fn own_write_does_not_emit_reloaded() {
    let (_directory, store) = fixture_store().await;
    let mut watcher = store.watch().await.expect("watcher");
    store
        .set(
            &["settings", "ui", "theme"],
            Value::String("dark".to_owned()),
        )
        .await
        .expect("set");
    assert!(
        tokio::time::timeout(Duration::from_millis(600), watcher.next())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn rename_trims_and_rejects_blank_name() {
    let (_directory, store) = fixture_store().await;
    let registry = ProjectRegistry::new(store.clone());
    let current = registry.current().expect("current").expect("project");
    assert!(matches!(
        registry.rename(current.directory(), "  ").await,
        Err(WorkspaceError::InvalidName)
    ));
    let renamed = registry
        .rename(current.directory(), "  Renamed  ")
        .await
        .expect("rename");
    assert_eq!(renamed.name(), "Renamed");
    assert_eq!(
        registry
            .current()
            .expect("current")
            .expect("project")
            .name(),
        "Renamed"
    );
}

#[tokio::test]
async fn rename_unknown_directory_is_not_found() {
    let (_directory, store) = fixture_store().await;
    let registry = ProjectRegistry::new(store);
    assert!(matches!(
        registry
            .rename(std::path::Path::new("/example/missing"), "Name")
            .await,
        Err(WorkspaceError::NotFound)
    ));
}

#[tokio::test]
async fn scene_register_dedupes_and_moves_to_front() {
    let (_directory, store) = fixture_store().await;
    let registry = ProjectRegistry::new(store);
    let first = tempfile::tempdir().expect("first");
    let second = tempfile::tempdir().expect("second");
    let root = WorkspaceRoot::open(first.path()).await.expect("root");
    let other = WorkspaceRoot::open(second.path()).await.expect("other");
    let scene = registry.register_scene(&root).await.expect("scene");
    assert_eq!(
        scene.name(),
        first.path().file_name().expect("name").to_str().unwrap()
    );
    registry.register_scene(&other).await.expect("other scene");
    registry.register_scene(&root).await.expect("dedupe");
    let scenes = registry.scenes().expect("scenes");
    assert_eq!(scenes.len(), 3);
    assert_eq!(
        scenes[0].directory(),
        std::fs::canonicalize(first.path()).expect("canonical")
    );
}

#[tokio::test]
async fn scene_rename_and_forget_keep_other_lists() {
    let (_directory, store) = fixture_store().await;
    let registry = ProjectRegistry::new(store.clone());
    let project = tempfile::tempdir().expect("project");
    let root = WorkspaceRoot::open(project.path()).await.expect("root");
    registry.register_scene(&root).await.expect("scene");
    let renamed = registry
        .rename_scene(project.path(), "Scene name")
        .await
        .expect("rename scene");
    assert_eq!(renamed.name(), "Scene name");
    assert_eq!(registry.scenes().expect("scenes").len(), 2);
    registry
        .forget_scene(project.path())
        .await
        .expect("forget scene");
    assert_eq!(registry.scenes().expect("scenes").len(), 1);
    assert_eq!(registry.recent().expect("projects").len(), 2);
}

#[tokio::test]
async fn key_order_is_preserved_when_only_workspace_is_built() {
    let (_directory, store) = fixture_store().await;
    let snapshot = store.snapshot();
    let keys = snapshot.keys().map(String::as_str).collect::<Vec<_>>();
    assert_eq!(keys.first(), Some(&"settings"));
    assert!(keys.contains(&"unknownRoot"));
}

#[tokio::test]
async fn legacy_settings_round_trip_preserves_unknown_fields() {
    let (directory, store) = fixture_store().await;
    let registry = ProjectRegistry::new(store.clone());
    assert_eq!(
        registry
            .current()
            .expect("current")
            .expect("project")
            .name(),
        "One"
    );
    assert_eq!(registry.recent().expect("recent").len(), 2);

    store
        .set(
            &["settings", "ui", "theme"],
            Value::String("light".to_owned()),
        )
        .await
        .expect("set");
    store.reload().await.expect("reload");
    let snapshot = store.snapshot();
    assert_eq!(snapshot["settings"]["ui"]["theme"], "light");
    assert_eq!(snapshot["settings"]["stores"]["other.store"]["keep"], "me");
    assert_eq!(snapshot["unknownRoot"]["nested"][1], false);
    assert_eq!(
        snapshot["settings"]["stores"]["openflow.projectList"]["sceneList"][0]["name"],
        "Scene"
    );
    assert_eq!(
        snapshot["settings"]["stores"]["openflow.projectList"]["unknownRegistryField"]["nested"][1],
        2
    );
    let on_disk: Value = serde_json::from_slice(
        &std::fs::read(directory.path().join("settings.json")).expect("read"),
    )
    .expect("json");
    assert_eq!(
        on_disk["settings"]["stores"]["openflow.projectList"]["project"]["extra"]["keep"],
        true
    );
}

#[tokio::test]
async fn written_settings_round_trip_preserves_unknown_fields_and_key_order() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("settings.json");
    let fixture = include_bytes!("../fixtures/legacy-settings-written.json");
    std::fs::write(&path, fixture).expect("fixture");
    let store = SettingsStore::open(directory.path()).await.expect("store");
    let registry = ProjectRegistry::new(store.clone());
    assert_eq!(
        registry
            .current()
            .expect("current")
            .expect("project")
            .name(),
        "一号项目"
    );
    assert_eq!(registry.recent().expect("recent").len(), 2);
    assert_eq!(registry.scenes().expect("scenes").len(), 1);

    let mut expected: Value = serde_json::from_slice(fixture).expect("json");
    expected["settings"]["ui"]["startupAnimation"] = Value::Bool(false);
    store
        .set(&["settings", "ui", "startupAnimation"], Value::Bool(false))
        .await
        .expect("set");
    store.reload().await.expect("reload");
    let written: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
    assert_eq!(
        serde_json::to_string(&written).expect("json"),
        serde_json::to_string(&expected).expect("json")
    );
    assert_eq!(
        written
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [
            "settings",
            "pluginInstalledAt",
            "mediaGenerationDisabledOnce",
            "mcpServers",
            "unknownTopLevel",
            "非ASCII顶层",
        ]
    );
    assert_eq!(
        written["settings"]["stores"]["openflow.projectList"]["projectList"][0]["未知项目字段"],
        "保留"
    );
    assert_eq!(written["非ASCII顶层"]["value"], "保留");
}

#[tokio::test]
async fn clearing_current_project_preserves_recent_projects_and_unknown_fields() {
    let (directory, store) = fixture_store().await;
    let registry = ProjectRegistry::new(store.clone());
    let before = store.snapshot();
    registry
        .clear_current(directory.path())
        .await
        .expect("unrelated close");
    assert_eq!(store.snapshot(), before);
    let current = registry.current().expect("settings").expect("current");
    registry
        .clear_current(current.directory())
        .await
        .expect("clear current");
    store.reload().await.expect("reload");
    assert!(registry.current().expect("settings").is_none());
    let mut expected = Value::Object(before);
    expected["settings"]["stores"]["openflow.projectList"]["project"] = Value::Null;
    assert_eq!(Value::Object(store.snapshot()), expected);
}

#[tokio::test]
async fn dotted_keys_are_literal_and_invalid_intermediates_are_rejected() {
    let (_directory, store) = fixture_store().await;
    store
        .set(
            &["settings", "stores", "a.b"],
            Value::String("literal".to_owned()),
        )
        .await
        .expect("dotted key");
    assert_eq!(store.snapshot()["settings"]["stores"]["a.b"], "literal");
    assert!(matches!(
        store
            .set(&["settings", "ui", "theme", "nested"], Value::Bool(true))
            .await,
        Err(WorkspaceError::InvalidSettingsValue)
    ));
}

#[tokio::test]
async fn corrupt_settings_remain_untouched() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("settings.json");
    std::fs::write(&path, b"{not json").expect("write");
    assert!(matches!(
        SettingsStore::open(directory.path()).await,
        Err(WorkspaceError::SettingsCorrupt)
    ));
    assert_eq!(std::fs::read(&path).expect("read"), b"{not json");
}

#[tokio::test]
async fn missing_settings_use_exclusive_create() {
    let directory = tempfile::tempdir().expect("tempdir");
    let store = SettingsStore::open(directory.path()).await.expect("store");
    store
        .set(&["settings", "ui"], serde_json::json!({"theme": "dark"}))
        .await
        .expect("set");
    let path = directory.path().join("settings.json");
    assert_eq!(
        std::fs::metadata(&path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    let value: Value = serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
    assert_eq!(value["settings"]["ui"]["theme"], "dark");
}

#[tokio::test]
async fn concurrent_setting_updates_and_external_conflict() {
    let directory = tempfile::tempdir().expect("tempdir");
    let store = SettingsStore::open(directory.path()).await.expect("store");
    let first = tokio::spawn({
        let store = store.clone();
        async move {
            store
                .set(
                    &["settings", "ui", "theme"],
                    Value::String("dark".to_owned()),
                )
                .await
        }
    });
    let second = tokio::spawn({
        let store = store.clone();
        async move {
            store
                .set(
                    &["settings", "ui", "language"],
                    Value::String("zh-CN".to_owned()),
                )
                .await
        }
    });
    first.await.expect("task").expect("first");
    second.await.expect("task").expect("second");
    let snapshot = store.snapshot();
    assert_eq!(snapshot["settings"]["ui"]["theme"], "dark");
    assert_eq!(snapshot["settings"]["ui"]["language"], "zh-CN");

    let path = directory.path().join("settings.json");
    let mut external: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
    external["settings"]["ui"]["theme"] = Value::String("light".to_owned());
    std::fs::write(&path, serde_json::to_vec(&external).expect("json")).expect("external");
    assert!(matches!(
        store
            .set(
                &["settings", "ui", "accent"],
                Value::String("blue".to_owned())
            )
            .await,
        Err(WorkspaceError::Conflict)
    ));
    store.reload().await.expect("reload");
    store
        .set(
            &["settings", "ui", "accent"],
            Value::String("blue".to_owned()),
        )
        .await
        .expect("after reload");
    let snapshot = store.snapshot();
    assert_eq!(snapshot["settings"]["ui"]["theme"], "light");
    assert_eq!(snapshot["settings"]["ui"]["accent"], "blue");
}

#[tokio::test]
async fn permissions_and_io_are_distinct_from_corruption() {
    let directory = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(directory.path().join("settings.json")).expect("directory");
    assert!(matches!(
        SettingsStore::open(directory.path()).await,
        Err(WorkspaceError::UnsupportedEntry)
    ));
    std::fs::remove_dir(directory.path().join("settings.json")).expect("remove directory");
    let path = directory.path().join("settings.json");
    std::fs::write(&path, b"{}").expect("write");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).expect("chmod");
    let result = SettingsStore::open(directory.path()).await;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("restore");
    assert!(matches!(result, Err(WorkspaceError::PermissionDenied)));
}

#[tokio::test]
async fn invalid_project_registry_is_preserved() {
    let directory = tempfile::tempdir().expect("tempdir");
    let project = tempfile::tempdir().expect("project");
    let root = WorkspaceRoot::open(project.path()).await.expect("root");
    let path = directory.path().join("settings.json");
    for invalid in [
        serde_json::json!([]),
        Value::Null,
        serde_json::json!({"projectList": [{"directory": "relative", "name": "Project", "lastOpenedAt": 1}]}),
    ] {
        let original =
            serde_json::json!({"settings": {"stores": {"openflow.projectList": invalid}}});
        let bytes = serde_json::to_vec(&original).expect("json");
        std::fs::write(&path, &bytes).expect("write");
        let store = SettingsStore::open(directory.path()).await.expect("store");
        let registry = ProjectRegistry::new(store);
        assert!(matches!(
            registry.current(),
            Err(WorkspaceError::InvalidSettingsValue)
        ));
        assert!(matches!(
            registry.recent(),
            Err(WorkspaceError::InvalidSettingsValue)
        ));
        assert!(matches!(
            registry.register(&root, None, None).await,
            Err(WorkspaceError::InvalidSettingsValue)
        ));
        assert_eq!(std::fs::read(&path).expect("read"), bytes);
    }
}

#[tokio::test]
async fn invalid_project_registry_parent_is_rejected() {
    let directory = tempfile::tempdir().expect("tempdir");
    let original = serde_json::json!({"settings": {"stores": "invalid"}});
    std::fs::write(
        directory.path().join("settings.json"),
        serde_json::to_vec(&original).expect("json"),
    )
    .expect("write");
    let store = SettingsStore::open(directory.path()).await.expect("store");
    let registry = ProjectRegistry::new(store);
    assert!(matches!(
        registry.current(),
        Err(WorkspaceError::InvalidSettingsValue)
    ));
    assert!(matches!(
        registry.recent(),
        Err(WorkspaceError::InvalidSettingsValue)
    ));
    let on_disk: Value = serde_json::from_slice(
        &std::fs::read(directory.path().join("settings.json")).expect("read"),
    )
    .expect("json");
    assert_eq!(on_disk["settings"]["stores"], "invalid");
}

#[tokio::test]
async fn project_registry_migrates_previous_directory() {
    let directory = tempfile::tempdir().expect("tempdir");
    let project = tempfile::tempdir().expect("project");
    let store = SettingsStore::open(directory.path()).await.expect("store");
    let registry = ProjectRegistry::new(store);
    let root = WorkspaceRoot::open(project.path()).await.expect("root");
    registry
        .register(&root, Some("Named"), None)
        .await
        .expect("register");
    let moved = project.path().with_extension("moved");
    std::fs::rename(project.path(), &moved).expect("move");
    let moved_root = WorkspaceRoot::open(&moved).await.expect("moved root");
    registry
        .register(&moved_root, Some("Destination name"), None)
        .await
        .expect("register destination");
    let entry = registry
        .register(&moved_root, None, Some(project.path()))
        .await
        .expect("migrate");
    assert_eq!(entry.name(), "Named");
    assert_eq!(
        entry.directory(),
        std::fs::canonicalize(&moved).expect("canonical")
    );
    assert_eq!(registry.recent().expect("recent").len(), 1);
    std::fs::rename(&moved, project.path()).expect("restore");
}

#[tokio::test]
async fn project_registry_preserves_data_and_deduplicates_by_identity() {
    let directory = tempfile::tempdir().expect("tempdir");
    let project_one = tempfile::tempdir().expect("project one");
    let project_two = tempfile::tempdir().expect("project two");
    std::fs::write(
        directory.path().join("settings.json"),
        serde_json::to_vec(&serde_json::json!({
            "settings": {
                "stores": {
                    "openflow.projectList": {
                        "project": null,
                        "projectList": [],
                        "sceneList": [{"directory": "/Users/example/Scene", "name": "Scene", "lastOpenedAt": 1}],
                        "unknown": {"keep": true}
                    }
                }
            },
            "rootUnknown": {"keep": "yes"}
        }))
        .expect("json"),
    )
    .expect("write");
    let store = SettingsStore::open(directory.path()).await.expect("store");
    let registry = ProjectRegistry::new(store.clone());
    let root_one = WorkspaceRoot::open(project_one.path()).await.expect("root");
    let entry = registry
        .register(&root_one, Some("One"), None)
        .await
        .expect("register one");
    assert_eq!(entry.name(), "One");
    assert_eq!(
        registry
            .current()
            .expect("current")
            .expect("project")
            .name(),
        "One"
    );

    let entry = registry
        .register(&root_one, None, None)
        .await
        .expect("rename one");
    assert_eq!(entry.name(), "One");
    assert_eq!(registry.recent().expect("recent").len(), 1);

    let alias = project_one.path().with_extension("alias");
    std::os::unix::fs::symlink(project_one.path(), &alias).expect("alias");
    let alias_root = WorkspaceRoot::open(&alias).await.expect("alias root");
    registry
        .register(&alias_root, None, None)
        .await
        .expect("alias register");
    assert_eq!(registry.recent().expect("recent").len(), 1);

    let root_two = WorkspaceRoot::open(project_two.path()).await.expect("root");
    registry
        .register(&root_two, Some("Two"), None)
        .await
        .expect("register two");
    assert_eq!(
        registry
            .current()
            .expect("current")
            .expect("project")
            .name(),
        "Two"
    );
    assert_eq!(registry.recent().expect("recent").len(), 2);

    registry.forget(project_two.path()).await.expect("forget");
    assert!(registry.current().expect("current").is_none());
    assert_eq!(registry.recent().expect("recent").len(), 1);
    let snapshot = store.snapshot();
    assert_eq!(
        snapshot["settings"]["stores"]["openflow.projectList"]["sceneList"][0]["name"],
        "Scene"
    );
    assert_eq!(
        snapshot["settings"]["stores"]["openflow.projectList"]["unknown"]["keep"],
        true
    );
    assert_eq!(snapshot["rootUnknown"]["keep"], "yes");
    std::fs::remove_file(alias).expect("remove alias");
}

#[tokio::test]
async fn open_creates_missing_data_directory_with_owner_only_mode() {
    let directory = tempfile::tempdir().expect("tempdir");
    let target = directory.path().join("missing").join("data");
    let store = SettingsStore::open(&target).await.expect("store");
    assert!(target.is_dir());
    assert_eq!(
        std::fs::metadata(&target)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    store
        .set(
            &["settings", "ui", "theme"],
            Value::String("dark".to_owned()),
        )
        .await
        .expect("set");
    assert_eq!(store.snapshot()["settings"]["ui"]["theme"], "dark");
}

#[tokio::test]
async fn scene_operations_preserve_unknown_fields() {
    let directory = tempfile::tempdir().expect("tempdir");
    let scene_dir = tempfile::tempdir().expect("scene");
    let alias = scene_dir.path().with_extension("alias");
    std::os::unix::fs::symlink(scene_dir.path(), &alias).expect("symlink");
    let canonical_scene = std::fs::canonicalize(scene_dir.path()).expect("canonical");
    std::fs::write(
        directory.path().join("settings.json"),
        serde_json::to_vec(&serde_json::json!({
            "settings": {
                "stores": {
                    "openflow.projectList": {
                        "project": null,
                        "sceneList": [
                            {
                                "directory": canonical_scene.to_str().expect("utf8"),
                                "name": "Original",
                                "lastOpenedAt": 1,
                                "customSceneField": {"keep": true}
                            },
                            {
                                "directory": alias.to_str().expect("utf8"),
                                "name": "Duplicate",
                                "lastOpenedAt": 2
                            }
                        ],
                        "projectList": [],
                        "unknownRegistryField": {"nested": [1, 2]}
                    }
                }
            },
            "unknownRoot": {"keep": "yes"}
        }))
        .expect("json"),
    )
    .expect("write");

    let store = SettingsStore::open(directory.path()).await.expect("store");
    let registry = ProjectRegistry::new(store.clone());
    let scene_root = WorkspaceRoot::open(&alias).await.expect("scene root");
    let registered = registry
        .register_scene(&scene_root)
        .await
        .expect("register scene");
    assert_eq!(registered.name(), "Original");
    assert_eq!(registry.scenes().expect("scenes").len(), 1);

    let snapshot = store.snapshot();
    let registry_object = snapshot["settings"]["stores"]["openflow.projectList"]
        .as_object()
        .expect("registry object");
    assert_eq!(
        registry_object
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [
            "project",
            "sceneList",
            "projectList",
            "unknownRegistryField"
        ]
    );
    assert_eq!(
        registry_object["sceneList"][0]["customSceneField"]["keep"],
        true
    );
    assert_eq!(registry_object["unknownRegistryField"]["nested"][1], 2);
    assert_eq!(snapshot["unknownRoot"]["keep"], "yes");

    let renamed = registry
        .rename_scene(scene_dir.path(), "Renamed Scene")
        .await
        .expect("rename scene");
    assert_eq!(renamed.name(), "Renamed Scene");
    let after_rename = store.snapshot();
    assert_eq!(
        after_rename["settings"]["stores"]["openflow.projectList"]["sceneList"][0]["customSceneField"]
            ["keep"],
        true
    );

    let revision_before_noop = store.revision();
    registry
        .forget_scene(std::path::Path::new("/example/nonexistent-scene"))
        .await
        .expect("noop forget");
    assert_eq!(store.revision(), revision_before_noop);

    registry
        .forget_scene(scene_dir.path())
        .await
        .expect("forget scene");
    assert!(registry.scenes().expect("scenes").is_empty());
    let after_forget = store.snapshot();
    assert_eq!(
        after_forget["settings"]["stores"]["openflow.projectList"]["unknownRegistryField"]["nested"]
            [1],
        2
    );
    assert_eq!(after_forget["unknownRoot"]["keep"], "yes");
    std::fs::remove_file(alias).expect("remove alias");
}
