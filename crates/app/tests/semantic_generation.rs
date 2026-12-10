mod common;

use app::{AppError, CreativeDefaults, NewSemanticProject, SymbolId};

const NOT_READY: &str = "generation.not_ready";

fn assert_not_ready<T>(result: Result<T, AppError>) {
    let error = result
        .err()
        .expect("semantic scheduling is not implemented");
    assert_eq!(error.code().as_str(), NOT_READY);
}

#[tokio::test]
async fn semantic_scheduling_entry_points_report_not_ready() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = temp.path().join("semantic-generation");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory, "semantic-generation")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    let node = SymbolId::parse("hero").expect("node");
    assert_not_ready(handle.preview_compilation(node.clone()));
    assert_not_ready(handle.plan_semantic_run(vec![node.clone()]));
    assert_not_ready(handle.plan_semantic_node(node));
    app.shutdown().await.expect("shutdown");
}
