use app::{
    App, AppConfig, ApprovalDecision, ApprovalId, LogConfig, PlatformPorts, ProjectLocation,
    QuestionAnswer, QuestionId, TaskId,
};

async fn start_app(temp: &tempfile::TempDir) -> (App, app::AppHandle) {
    let data = temp.path().join("data");
    let install = temp.path().join("install");
    std::fs::create_dir_all(&data).expect("data dir");
    std::fs::create_dir_all(&install).expect("install dir");
    let config = AppConfig::new(
        data,
        install,
        LogConfig::new(temp.path().join("logs"), "0.1.0"),
    )
    .with_runtime(tokio::runtime::Handle::current());
    let app = App::start(config, PlatformPorts::default())
        .await
        .expect("start app");
    let handle = app.handle();
    (app, handle)
}

#[tokio::test]
async fn unknown_task_and_expired_interactions_return_stable_errors() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = start_app(&temp).await;

    let missing_task = TaskId::new();
    assert!(handle.task(&missing_task).is_none());
    let cancel_err = handle
        .cancel(&missing_task)
        .expect_err("unknown task cannot cancel");
    assert_eq!(cancel_err.code().as_str(), "app.task_not_found");

    let question_err = handle
        .answer_question(
            QuestionId::from_host("missing-q"),
            QuestionAnswer::default(),
        )
        .expect_err("missing question");
    assert_eq!(question_err.code().as_str(), "app.request_expired");

    let approval_err = handle
        .answer_approval(
            ApprovalId::from_host("missing-a"),
            ApprovalDecision::Approve,
        )
        .expect_err("missing approval");
    assert_eq!(approval_err.code().as_str(), "app.approval_not_found");

    let (snapshot, _events) = handle.subscribe();
    assert!(snapshot.tasks().is_empty());
    assert!(snapshot.pending_questions().is_empty());
    assert!(snapshot.pending_approvals().is_empty());

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn project_switch_keeps_snapshot_consistent_with_empty_pending_interactions() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = start_app(&temp).await;
    let project_a = temp.path().join("project-a");
    let project_b = temp.path().join("project-b");
    std::fs::create_dir_all(&project_a).expect("a");
    std::fs::create_dir_all(&project_b).expect("b");

    handle
        .open_project(ProjectLocation::new(project_a))
        .await
        .expect("open a");
    handle
        .open_project(ProjectLocation::new(project_b))
        .await
        .expect("open b");

    let (snapshot, _events) = handle.subscribe();
    assert!(snapshot.project().is_some());
    assert!(snapshot.pending_questions().is_empty());
    assert!(snapshot.pending_approvals().is_empty());

    app.shutdown().await.expect("shutdown");
}
