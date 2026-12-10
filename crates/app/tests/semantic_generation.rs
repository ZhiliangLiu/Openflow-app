mod common;

use std::path::PathBuf;

use app::{
    AppHandle, CreativeDefaults, NewSemanticProject, ProjectPatch, ProjectSummary,
    ProjectTransaction, RunDisposition, RunQuote, RunQuoteReason, RunQuoteState, SymbolId,
};
use types::CancellationToken;

async fn create_semantic_project(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    name: &str,
) -> (ProjectSummary, PathBuf) {
    let directory = temp.path().join(name);
    std::fs::create_dir_all(&directory).expect("project directory");
    let summary = handle
        .create_semantic_project(
            NewSemanticProject::new(directory.clone(), name)
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    (summary, directory)
}

async fn write_file(handle: &AppHandle, text: &str, body: &str) {
    let path = app::WorkspacePath::parse(text).expect("workspace path");
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                path,
                body.as_bytes().to_vec(),
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("write file");
}

async fn plan(handle: &AppHandle, targets: Vec<SymbolId>) -> Result<RunQuote, app::AppError> {
    handle
        .plan_semantic_run(targets)
        .expect("plan handle")
        .result()
        .await
}

fn symbol(value: &str) -> SymbolId {
    SymbolId::parse(value).expect("symbol")
}

fn locked_node() -> &'static str {
    r#"<text-gen id="hero" name="主角" locked="true">
  <params provider="studio" model="text-preview" />
  <prompt>写一段开头。</prompt>
</text-gen>
"#
}

fn document() -> &'static str {
    "---\nid: script\nkind: script\nname: Script\n---\n\n## Intro {#s01}\n\nBody.\n"
}

#[tokio::test]
async fn plan_rejects_unknown_targets_and_non_generation_nodes() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, _directory) = create_semantic_project(&handle, &temp, "targets").await;
    let error = plan(&handle, vec![symbol("missing")])
        .await
        .expect_err("unknown target");
    assert_eq!(error.code().as_str(), "project_model.ref.root_missing");
    write_file(&handle, "docs/script.md", document()).await;
    let error = plan(&handle, vec![symbol("script")])
        .await
        .expect_err("document is not a generation node");
    assert_eq!(error.code().as_str(), "app.node_not_runnable");
    let error = plan(&handle, Vec::new())
        .await
        .expect_err("empty targets are rejected");
    assert_eq!(error.code().as_str(), "app.node_not_runnable");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn preview_rejects_unknown_and_non_generation_nodes() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, _directory) = create_semantic_project(&handle, &temp, "preview").await;
    let result = handle
        .preview_compilation(symbol("missing"))
        .expect("preview handle")
        .result()
        .await
        .expect("compiled result");
    assert!(matches!(result, app::CompileResult::Invalid(_)));
    if let app::CompileResult::Invalid(diagnostics) = result {
        assert_eq!(
            diagnostics[0].code().as_str(),
            "project_model.ref.root_missing"
        );
    }
    write_file(&handle, "docs/script.md", document()).await;
    let result = handle
        .preview_compilation(symbol("script"))
        .expect("preview handle")
        .result()
        .await
        .expect("compiled result");
    assert!(matches!(result, app::CompileResult::Invalid(_)));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn locked_targets_quote_as_reused_and_run_reports_locked() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, _directory) = create_semantic_project(&handle, &temp, "locked").await;
    write_file(&handle, "nodes/hero.xml", locked_node()).await;
    let quote = plan(&handle, vec![symbol("hero")])
        .await
        .expect("quote locked target");
    assert!(quote.layers().is_empty());
    assert_eq!(quote.entries().len(), 1);
    let entry = &quote.entries()[0];
    assert_eq!(entry.node(), &symbol("hero"));
    assert_eq!(entry.reason(), RunQuoteReason::Reused { locked: true });
    assert!(matches!(entry.quote(), RunQuoteState::Unknown));
    let summary = handle
        .run_semantic_plan(quote.clone(), app::CascadeMode::Automatic)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    assert_eq!(summary.outcomes().len(), 1);
    assert_eq!(summary.outcomes()[0].node(), &symbol("hero"));
    assert_eq!(summary.outcomes()[0].disposition(), RunDisposition::Locked);
    let error = handle
        .run_semantic_plan(quote, app::CascadeMode::Automatic)
        .expect("second run handle")
        .result()
        .await
        .expect_err("a quote is admitted once");
    assert_eq!(error.code().as_str(), "project_model.stale_plan");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn single_node_plan_skips_a_locked_producer() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, _directory) = create_semantic_project(&handle, &temp, "single").await;
    write_file(&handle, "nodes/hero.xml", locked_node()).await;
    let quote = handle
        .plan_semantic_node(symbol("hero"))
        .expect("plan handle")
        .result()
        .await
        .expect("quote locked node");
    assert!(quote.layers().is_empty());
    assert_eq!(quote.entries().len(), 1);
    assert_eq!(
        quote.entries()[0].reason(),
        RunQuoteReason::Reused { locked: true }
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn a_quote_from_another_project_is_stale() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, _directory) = create_semantic_project(&handle, &temp, "first").await;
    write_file(&handle, "nodes/hero.xml", locked_node()).await;
    let quote = plan(&handle, vec![symbol("hero")])
        .await
        .expect("quote locked target");
    create_semantic_project(&handle, &temp, "second").await;
    let error = handle
        .run_semantic_plan(quote, app::CascadeMode::Automatic)
        .expect("run handle")
        .result()
        .await
        .expect_err("quote belongs to the previous project session");
    assert_eq!(error.code().as_str(), "project_model.stale_plan");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn dependency_cycles_block_planning() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, _directory) = create_semantic_project(&handle, &temp, "cycle").await;
    write_file(
        &handle,
        "nodes/a.xml",
        r#"<image-gen id="a" name="A">
  <params provider="studio" model="image-preview" />
  <prompt>@{b}</prompt>
</image-gen>
"#,
    )
    .await;
    write_file(
        &handle,
        "nodes/b.xml",
        r#"<image-gen id="b" name="B">
  <params provider="studio" model="image-preview" />
  <prompt>@{a}</prompt>
</image-gen>
"#,
    )
    .await;
    let error = plan(&handle, vec![symbol("a")])
        .await
        .expect_err("cycle is blocked");
    assert_eq!(error.code().as_str(), "project_model.dependency_cycle");
    app.shutdown().await.expect("shutdown");
}
