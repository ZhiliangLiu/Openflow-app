use crate::common;

use app::{
    App, AppConfig, ApprovalDecision, ApprovalId, LogConfig, PlatformPorts, QuestionAnswer,
    QuestionId, TaskId,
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

    let skip_err = handle
        .skip_question(QuestionId::from_host("missing-q"))
        .expect_err("missing skipped question");
    assert_eq!(skip_err.code().as_str(), "app.request_expired");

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
async fn semantic_project_switch_keeps_snapshot_consistent_with_empty_pending_interactions() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;

    let (first, _) = common::create_semantic_project(&handle, &temp, "project-a").await;
    let (second, _) = common::create_semantic_project(&handle, &temp, "project-b").await;
    assert_ne!(first.name(), second.name());
    assert_eq!(
        Some(
            handle
                .semantic_snapshot()
                .expect("semantic snapshot")
                .project_id()
        ),
        second.project_id()
    );

    let (snapshot, _events) = handle.subscribe();
    assert!(snapshot.project().is_some());
    assert!(snapshot.pending_questions().is_empty());
    assert!(snapshot.pending_approvals().is_empty());

    app.shutdown().await.expect("shutdown");
}
