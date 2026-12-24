use std::fs;
use std::time::Duration;

use app::{
    App, AppConfig, FlushOutcome, NewSemanticProject, PlatformPorts, ProjectLocation,
    SettingsPatch, WorkspacePath,
};
use logging::{LogConfig, LogQuery};
use serde_json::{Map, Value};

#[tokio::test]
async fn startup_registers_business_log_vocabularies_and_queries_structured_events() {
    let root = tempfile::tempdir().expect("tempdir");
    let data = root.path().join("data");
    let installation = root.path().join("installation");
    let project = root.path().join("project");
    for directory in [&data, &installation, &project] {
        fs::create_dir_all(directory).expect("create directory");
    }

    let log_config = LogConfig::new(data.join("logs"), "0.1.0")
        .with_filter("debug")
        .with_stderr(false);
    let config = AppConfig::new(data, installation, log_config)
        .with_lock_directory(root.path().join("locks"))
        .with_runtime(tokio::runtime::Handle::current());

    let mut app = App::start(config, PlatformPorts::default())
        .await
        .expect("start app");
    let handle = app.handle();

    let snapshot = handle.subscribe().0;
    assert!(
        !snapshot
            .unavailable_capabilities()
            .iter()
            .any(|error| error.code().as_str() == "app.logging_unavailable")
    );

    let log_handle = handle
        .logs()
        .handle()
        .expect("logging handle initialized without InvalidEvents")
        .clone();

    let settings = handle.settings().await.expect("load settings");
    let patch = SettingsPatch::new(Map::new()).with_path(
        vec!["settings".into(), "ui".into(), "theme".into()],
        Value::String("dark".into()),
    );
    handle
        .update_settings(settings.revision().clone(), patch)
        .await
        .expect("update settings");

    handle
        .create_semantic_project(NewSemanticProject::new(project.clone(), "Vocabulary Test"))
        .await
        .expect("create semantic project");
    std::fs::write(project.join("notes.md"), b"# Notes\n").expect("write document");
    handle
        .open_project(ProjectLocation::new(project))
        .await
        .expect("open semantic project");
    let document = handle
        .open_document(&WorkspacePath::parse("notes.md").expect("document path"))
        .await
        .expect("open document");
    assert_eq!(document.text().as_ref(), "# Notes\n");
    handle
        .list_project_entries(&WorkspacePath::parse("").expect("root path"))
        .await
        .expect("list project entries");

    assert_eq!(
        log_handle.flush(Duration::from_secs(2)),
        FlushOutcome::Written
    );

    let page = log_handle
        .query(LogQuery::new().with_limit(500))
        .expect("query logs");
    let records = page.records();

    assert!(
        records
            .iter()
            .any(|record| record.target() == "app" && record.message() == "app.started")
    );
    assert!(records.iter().any(|record| {
        record.target() == "app" && record.message() == "app.semantic_project_created"
    }));
    let project_opened = records
        .iter()
        .find(|record| record.target() == "app" && record.message() == "app.project_opened")
        .expect("app.project_opened record");
    for field in [
        "duration_ms",
        "workspace_open_ms",
        "resolve_plan_ms",
        "watch_ms",
        "settle_ms",
        "prepare_ms",
        "discover_ms",
        "snapshot_ms",
        "recover_tasks_ms",
        "registry_ms",
        "close_prev_ms",
    ] {
        assert!(
            project_opened
                .fields()
                .iter()
                .any(|(name, value)| name == field && value.parse::<u64>().is_ok()),
            "{field} missing from app.project_opened"
        );
    }

    let settings_saved = records
        .iter()
        .find(|record| {
            record.target() == "workspace" && record.message() == "workspace.settings_saved"
        })
        .expect("workspace.settings_saved record");
    assert!(
        settings_saved
            .fields()
            .iter()
            .any(|(name, value)| name == "state" && value == "success")
    );
    assert!(
        settings_saved
            .fields()
            .iter()
            .any(|(name, value)| name == "duration_ms" && value.parse::<u64>().is_ok())
    );

    let root_opened = records
        .iter()
        .find(|record| {
            record.target() == "workspace" && record.message() == "workspace.root_opened"
        })
        .expect("workspace.root_opened record");
    assert!(
        root_opened
            .fields()
            .iter()
            .any(|(name, value)| name == "duration_ms" && value.parse::<u64>().is_ok())
    );

    let document_open = records
        .iter()
        .find(|record| record.message() == "document.perf_open")
        .expect("document.perf_open record");
    assert_eq!(document_open.target(), "document");
    for field in [
        "queue_us",
        "state_lock_us",
        "read_us",
        "decode_us",
        "total_ms",
        "bytes",
    ] {
        assert!(
            document_open
                .fields()
                .iter()
                .any(|(name, value)| name == field && value.parse::<f64>().is_ok()),
            "{field} missing from document.perf_open"
        );
    }

    let list = records
        .iter()
        .find(|record| record.message() == "workspace.perf_list")
        .expect("workspace.perf_list record");
    assert_eq!(list.target(), "workspace");
    for field in ["queue_us", "state_lock_us", "read_us", "entries"] {
        assert!(
            list.fields()
                .iter()
                .any(|(name, value)| name == field && value.parse::<u64>().is_ok()),
            "{field} missing from workspace.perf_list"
        );
    }
    assert!(
        list.fields()
            .iter()
            .any(|(name, value)| name == "total_ms" && value.parse::<f64>().is_ok())
    );

    let filtered = log_handle
        .query(LogQuery::new().with_text("app.started").with_limit(20))
        .expect("query filtered logs");
    assert!(
        filtered
            .records()
            .iter()
            .any(|record| record.message() == "app.started")
    );

    assert_eq!(
        app.shutdown().await.expect("shutdown"),
        FlushOutcome::Written
    );
}
