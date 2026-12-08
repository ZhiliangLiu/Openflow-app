mod common;

use app::{WorkspacePath, project_export_file_name};

#[tokio::test]
async fn overview_rename_and_create_canvas() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, project) = common::create_project(&handle, &temp, "project").await;
    std::fs::create_dir_all(project.join("assets/nested")).expect("assets");
    std::fs::write(project.join("assets/nested/cover.png"), b"png").expect("cover");
    std::fs::write(project.join("notes.txt"), b"notes").expect("notes");
    let overview = handle.project_overview(&project).await.expect("overview");
    assert!(overview.canvas_count() >= 1);
    assert!(overview.cover().is_some());
    assert!(!overview.truncated());

    let renamed = handle
        .rename_project(&project, "Renamed")
        .await
        .expect("rename");
    assert_eq!(renamed.name(), "Renamed");
    let changed = handle
        .create_canvas(&common::path("new.json"))
        .await
        .expect("create canvas");
    assert_eq!(changed.path(), &common::path("new.json"));
    let error = handle
        .create_canvas(&common::path("new.json"))
        .await
        .expect_err("duplicate canvas");
    assert_eq!(error.code().as_str(), "workspace.already_exists");
    let blank = handle
        .rename_project(&project, "   ")
        .await
        .expect_err("blank name");
    assert_eq!(blank.code().as_str(), "workspace.invalid_name");
    let missing = handle
        .rename_project(&temp.path().join("missing"), "Name")
        .await
        .expect_err("missing project");
    assert_eq!(missing.code().as_str(), "workspace.not_found");
    let _ = WorkspacePath::parse("x");
    app.shutdown().await.expect("shutdown");
}

#[test]
fn export_file_names_are_sanitized() {
    assert_eq!(project_export_file_name(""), "Openflow.zip");
    assert_eq!(project_export_file_name("CON.txt"), "Openflow.zip");
    assert_eq!(project_export_file_name("aux   "), "Openflow.zip");
    assert_eq!(project_export_file_name("...."), "Openflow.zip");
    assert_eq!(project_export_file_name("a<b>:c.zip"), "a_b__c.zip.zip");
    assert_eq!(
        project_export_file_name(&"中".repeat(200)),
        format!("{}.zip", "中".repeat(120))
    );
}
