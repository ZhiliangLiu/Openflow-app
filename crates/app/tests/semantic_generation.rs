mod common;

use app::{
    AdoptSemanticTake, AppError, AppHandle, CandidateTakeId, CascadeMode, CreativeDefaults,
    NewSemanticProject, RunQuote, RunSummary, SymbolId, TaskHandle, TaskId,
};
use types::CancellationToken;

const NOT_READY: &str = "generation.not_ready";

fn assert_not_ready<T>(result: Result<T, AppError>) {
    let error = result
        .err()
        .expect("semantic generation is not implemented");
    assert_eq!(error.code().as_str(), NOT_READY);
}

#[tokio::test]
async fn semantic_generation_entry_points_report_not_ready() {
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
    let epoch = handle.project_epoch().expect("project epoch");
    assert_not_ready(handle.preview_compilation(node.clone()));
    assert_not_ready(handle.plan_semantic_run(vec![node.clone()]));
    assert_not_ready(handle.plan_semantic_node(node.clone()));
    assert_not_ready(handle.semantic_candidate_takes(node.clone()));
    assert_not_ready(handle.resume_semantic_generation(TaskId::new()));
    let take = CandidateTakeId::new(TaskId::new(), 0);
    let adoption = AdoptSemanticTake::new(epoch, node, take, 1);
    assert_not_ready(
        handle
            .adopt_semantic_take(adoption, CancellationToken::new())
            .await,
    );
    let run_entry: fn(
        &AppHandle,
        RunQuote,
        CascadeMode,
    ) -> Result<TaskHandle<RunSummary>, AppError> = AppHandle::run_semantic_plan;
    assert!(std::mem::size_of_val(&run_entry) > 0);
    app.shutdown().await.expect("shutdown");
}
