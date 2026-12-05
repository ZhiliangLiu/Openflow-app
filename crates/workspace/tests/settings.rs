use std::os::unix::fs::PermissionsExt;

use serde_json::Value;
use workspace::ProjectRegistry;
use workspace::SettingsStore;
use workspace::WorkspaceError;
use workspace::WorkspaceRoot;

async fn fixture_store() -> (tempfile::TempDir, SettingsStore) {
    let directory = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        directory.path().join("settings.json"),
        include_bytes!("fixtures/legacy-settings.json"),
    )
    .expect("fixture");
    let store = SettingsStore::open(directory.path()).await.expect("store");
    (directory, store)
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
