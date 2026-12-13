use crate::common;

use app::{AppEvent, AppEventDelivery, ApprovalId, QuestionId};

#[tokio::test]
async fn pending_reads_are_synchronous_and_project_events_are_published() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    assert!(
        handle
            .pending_question(&QuestionId::from_host("missing"))
            .is_none()
    );
    assert!(
        handle
            .pending_approval(&ApprovalId::from_host("missing"))
            .is_none()
    );
    let (snapshot, mut events) = handle.subscribe();
    assert!(snapshot.documents().is_empty());
    let _ = common::create_project(&handle, &temp, "project").await;
    let mut saw_projects = false;
    for _ in 0..20 {
        match tokio::time::timeout(std::time::Duration::from_millis(50), events.next()).await {
            Ok(Some(AppEventDelivery::Event { event, .. })) => {
                if matches!(event, AppEvent::ProjectsChanged) {
                    saw_projects = true;
                    break;
                }
            }
            _ => break,
        }
    }
    assert!(saw_projects);
    app.shutdown().await.expect("shutdown");
}
