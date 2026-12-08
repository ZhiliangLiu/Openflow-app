#![cfg(feature = "test-support")]

use app::test_support::{RecordingPlatformPorts, TestAppHarness};
use app::{NewProject, SaveTarget, WorkspacePath};

#[tokio::test]
async fn harness_starts_records_ports_and_shuts_down() {
    let save = tempfile::tempdir().expect("save");
    let save_target = SaveTarget::new(save.path().join("project.zip"));
    let ports = RecordingPlatformPorts::new()
        .with_save_target(Some(save_target))
        .with_confirmation(true);
    let harness = TestAppHarness::start_with_ports(ports)
        .await
        .expect("start harness");
    let handle = harness.handle();
    let project = tempfile::tempdir().expect("project");
    std::fs::create_dir_all(project.path()).expect("project dir");
    handle
        .create_project(NewProject::new(project.path().to_path_buf()))
        .await
        .expect("create project");
    let canvas = WorkspacePath::parse("画布1.json").expect("canvas");
    handle.reveal_project_entry(&canvas).await.expect("reveal");
    assert_eq!(harness.ports().revealed_paths().len(), 1);
    handle.open_url("https://example.com").await.expect("url");
    assert_eq!(harness.ports().opened_urls(), vec!["https://example.com"]);
    let selected = handle
        .select_save_file("project.zip".into())
        .await
        .expect("select save")
        .expect("target");
    assert_eq!(selected.path(), save.path().join("project.zip"));
    harness.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn reveal_registered_project_rejects_unregistered_directory() {
    let harness = TestAppHarness::start().await.expect("start harness");
    let handle = harness.handle();
    let project = tempfile::tempdir().expect("project");
    handle
        .create_project(NewProject::new(project.path().to_path_buf()))
        .await
        .expect("create project");
    let registered = handle.list_projects().await.expect("projects")[0]
        .directory()
        .to_path_buf();
    let unregistered = tempfile::tempdir().expect("unregistered");

    let error = handle
        .reveal_registered_project(unregistered.path())
        .await
        .expect_err("unregistered directory is rejected");
    assert_eq!(error.code().as_str(), "app.project_not_registered");
    assert!(harness.ports().revealed_paths().is_empty());

    handle
        .reveal_registered_project(&registered)
        .await
        .expect("reveal registered project");
    assert_eq!(harness.ports().revealed_paths(), vec![registered]);
    harness.shutdown().await.expect("shutdown");
}
