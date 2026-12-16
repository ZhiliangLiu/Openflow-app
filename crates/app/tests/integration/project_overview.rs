use crate::common;

use app::{SemanticCanvasCreation, project_export_file_name};

#[tokio::test]
async fn overview_rename_and_create_canvas() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, project) = common::create_semantic_project(&handle, &temp, "project").await;
    std::fs::create_dir_all(project.join("media/imports")).expect("media");
    std::fs::write(project.join("media/imports/cover.png"), b"png").expect("cover");
    let manifest = common::semantic_manifest_text(&project);
    let manifest = manifest.replacen(
        "[creative_defaults]",
        "cover = \"media/imports/cover.png\"\n\n[creative_defaults]",
        1,
    );
    std::fs::write(project.join("openflow.toml"), manifest).expect("manifest");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh manifest revision");
    let overview = handle.project_overview(&project).await.expect("overview");
    assert_eq!(overview.canvas_count(), 1);
    let cover = project
        .join("media/imports/cover.png")
        .canonicalize()
        .expect("cover");
    assert_eq!(overview.cover(), Some(cover.as_path()));
    assert!(!overview.truncated());

    let renamed = handle
        .rename_project(&project, "Renamed")
        .await
        .expect("rename");
    assert_eq!(renamed.name(), "Renamed");
    assert!(common::semantic_manifest_text(&project).contains("name = \"Renamed\""));
    let created = handle
        .create_semantic_canvas(
            SemanticCanvasCreation::new(common::path("canvases/second/canvas.json"), "second", "Second"),
            types::CancellationToken::new(),
        )
        .await
        .expect("create canvas");
    assert_eq!(created.path(), &common::path("canvases/second/canvas.json"));
    let error = handle
        .create_semantic_canvas(
            SemanticCanvasCreation::new(common::path("canvases/second/canvas.json"), "second", "Second"),
            types::CancellationToken::new(),
        )
        .await
        .expect_err("duplicate canvas");
    assert_eq!(error.code().as_str(), "project_model.revision_conflict");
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
