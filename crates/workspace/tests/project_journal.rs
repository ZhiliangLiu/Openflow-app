use std::collections::HashSet;
use types::CancellationToken;
use workspace::FileRevision;
use workspace::JournalFault;
use workspace::LocalStateStatus;
use workspace::ProjectChange;
use workspace::ProjectRegistry;
use workspace::ProjectWriteBatch;
use workspace::RecoveryConflict;
use workspace::SettingsStore;
use workspace::Workspace;
use workspace::WorkspaceError;
use workspace::WorkspacePath;
use workspace::WorkspaceRoot;
use workspace::WriteMode;
use workspace::json;

async fn temporary_project() -> (tempfile::TempDir, WorkspaceRoot, Workspace) {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = WorkspaceRoot::open(directory.path()).await.expect("root");
    let workspace = Workspace::new(root.clone());
    (directory, root, workspace)
}

fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("path")
}

fn revision_of(bytes: &[u8]) -> FileRevision {
    workspace::FileRevision::from_bytes(bytes)
}

fn disk(directory: &tempfile::TempDir, name: &str) -> Vec<u8> {
    std::fs::read(directory.path().join(name)).expect("read disk file")
}

fn write_disk(directory: &tempfile::TempDir, name: &str, bytes: &[u8]) {
    if let Some(parent) = directory.path().join(name).parent() {
        std::fs::create_dir_all(parent).expect("create fixture directory");
    }
    std::fs::write(directory.path().join(name), bytes).expect("write fixture file");
}

fn record_count(directory: &tempfile::TempDir) -> usize {
    match std::fs::read_dir(directory.path().join(".openflow/journal")) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .count(),
        Err(_) => 0,
    }
}

async fn read_revision(workspace: &Workspace, name: &str) -> FileRevision {
    let content = workspace
        .read(&path(name), &CancellationToken::new())
        .await
        .expect("read revision");
    content.into_parts().1
}

#[tokio::test]
async fn sync_publication_writes_creates_deletes_and_moves() {
    let (directory, _root, workspace) = temporary_project().await;
    write_disk(&directory, "docs/a.xml", b"old a");
    write_disk(&directory, "docs/b.xml", b"old b");
    write_disk(&directory, "docs/delete.md", b"delete me");
    write_disk(&directory, "docs/move.md", b"move me");
    let a_revision = read_revision(&workspace, "docs/a.xml").await;
    let delete_revision = read_revision(&workspace, "docs/delete.md").await;
    let move_revision = read_revision(&workspace, "docs/move.md").await;
    let mut batch = ProjectWriteBatch::new();
    batch.push(ProjectChange::write(
        path("docs/a.xml"),
        b"new a".to_vec(),
        Some(a_revision),
    ));
    batch.push(ProjectChange::create(
        path("docs/c.xml"),
        b"created".to_vec(),
    ));
    batch.push(ProjectChange::delete(
        path("docs/delete.md"),
        delete_revision,
    ));
    batch.push(ProjectChange::move_file(
        path("docs/move.md"),
        path("docs/moved.md"),
        move_revision,
    ));
    let receipt = workspace
        .publish_batch(batch, &CancellationToken::new())
        .await
        .expect("publish");
    assert!(!receipt.transaction_id().is_empty());
    assert_eq!(disk(&directory, "docs/a.xml"), b"new a");
    assert_eq!(disk(&directory, "docs/c.xml"), b"created");
    assert!(!directory.path().join("docs/delete.md").exists());
    assert!(!directory.path().join("docs/move.md").exists());
    assert_eq!(disk(&directory, "docs/moved.md"), b"move me");
    assert_eq!(
        receipt.revision(&path("docs/a.xml")),
        Some(&revision_of(b"new a"))
    );
    assert_eq!(
        receipt.revision(&path("docs/c.xml")),
        Some(&revision_of(b"created"))
    );
    assert_eq!(record_count(&directory), 0);
}

#[tokio::test]
async fn stale_batch_is_rejected_before_any_publication() {
    let (directory, _root, workspace) = temporary_project().await;
    write_disk(&directory, "a.xml", b"old a");
    write_disk(&directory, "b.xml", b"old b");
    let a_revision = read_revision(&workspace, "a.xml").await;
    let mut batch = ProjectWriteBatch::new();
    batch.push(ProjectChange::write(
        path("a.xml"),
        b"new a".to_vec(),
        Some(a_revision),
    ));
    batch.push(ProjectChange::delete(
        path("b.xml"),
        revision_of(b"the wrong content"),
    ));
    let result = workspace
        .publish_batch(batch, &CancellationToken::new())
        .await;
    assert!(matches!(result, Err(WorkspaceError::Conflict)));
    assert_eq!(disk(&directory, "a.xml"), b"old a");
    assert_eq!(disk(&directory, "b.xml"), b"old b");
    assert_eq!(record_count(&directory), 0);
}

#[tokio::test]
async fn restart_recovery_completes_or_discards_after_every_journal_step() {
    let faults = [
        JournalFault::Stage,
        JournalFault::Intent,
        JournalFault::Commit,
        JournalFault::Apply { change: 0 },
        JournalFault::Apply { change: 1 },
        JournalFault::Apply { change: 2 },
        JournalFault::DirectorySync,
        JournalFault::Cleanup,
    ];
    for fault in faults {
        let (directory, root, _workspace) = temporary_project().await;
        write_disk(&directory, "a.xml", b"a0");
        write_disk(&directory, "b.md", b"b0");
        let a_revision = revision_of(b"a0");
        let b_revision = revision_of(b"b0");
        let mut batch = ProjectWriteBatch::new();
        batch.push(ProjectChange::write(
            path("a.xml"),
            b"a1".to_vec(),
            Some(a_revision),
        ));
        batch.push(ProjectChange::create(path("c.xml"), b"c1".to_vec()));
        batch.push(ProjectChange::delete(path("b.md"), b_revision));
        let failing = Workspace::new(root.clone()).with_journal_fault(fault);
        let result = failing
            .publish_batch(batch, &CancellationToken::new())
            .await;
        assert!(result.is_err(), "{fault:?} should abort");
        let restarted_root = WorkspaceRoot::open(directory.path())
            .await
            .expect("reopen root");
        let restarted = Workspace::new(restarted_root);
        let report = restarted
            .recover_project(&CancellationToken::new())
            .await
            .expect("recover");
        assert!(report.is_clean(), "{fault:?}: {report:?}");
        let committed = matches!(
            fault,
            JournalFault::Apply { .. } | JournalFault::DirectorySync | JournalFault::Cleanup
        );
        if committed {
            assert_eq!(report.completed(), 1, "{fault:?}");
            assert_eq!(report.discarded(), 0, "{fault:?}");
            assert_eq!(disk(&directory, "a.xml"), b"a1", "{fault:?}");
            assert_eq!(disk(&directory, "c.xml"), b"c1", "{fault:?}");
            assert!(!directory.path().join("b.md").exists(), "{fault:?}");
        } else {
            assert_eq!(report.completed(), 0, "{fault:?}");
            assert_eq!(report.discarded(), 1, "{fault:?}");
            assert_eq!(disk(&directory, "a.xml"), b"a0", "{fault:?}");
            assert!(!directory.path().join("c.xml").exists(), "{fault:?}");
            assert_eq!(disk(&directory, "b.md"), b"b0", "{fault:?}");
        }
        assert_eq!(record_count(&directory), 0, "{fault:?}");
        let repeated = restarted
            .recover_project(&CancellationToken::new())
            .await
            .expect("second recovery");
        assert!(repeated.is_clean(), "{fault:?}");
        assert_eq!((repeated.completed(), repeated.discarded()), (0, 0));
    }
}

#[tokio::test]
async fn external_replacement_after_read_is_a_revision_conflict() {
    let (directory, _root, workspace) = temporary_project().await;
    write_disk(&directory, "a.xml", b"one");
    let expected = read_revision(&workspace, "a.xml").await;
    write_disk(&directory, "a.xml", b"two");
    let mut batch = ProjectWriteBatch::new();
    batch.push(ProjectChange::write(
        path("a.xml"),
        b"three".to_vec(),
        Some(expected),
    ));
    let result = workspace
        .publish_batch(batch, &CancellationToken::new())
        .await;
    assert!(matches!(result, Err(WorkspaceError::Conflict)));
    assert_eq!(disk(&directory, "a.xml"), b"two");
}

#[tokio::test]
async fn concurrent_batches_on_the_same_files_have_one_winner() {
    let (directory, _root, workspace) = temporary_project().await;
    write_disk(&directory, "a.xml", b"a0");
    write_disk(&directory, "b.xml", b"b0");
    let a_revision = read_revision(&workspace, "a.xml").await;
    let b_revision = read_revision(&workspace, "b.xml").await;
    let mut first = ProjectWriteBatch::new();
    first.push(ProjectChange::write(
        path("a.xml"),
        b"a1".to_vec(),
        Some(a_revision.clone()),
    ));
    first.push(ProjectChange::write(
        path("b.xml"),
        b"b1".to_vec(),
        Some(b_revision.clone()),
    ));
    let mut second = ProjectWriteBatch::new();
    second.push(ProjectChange::write(
        path("a.xml"),
        b"a2".to_vec(),
        Some(a_revision),
    ));
    second.push(ProjectChange::write(
        path("b.xml"),
        b"b2".to_vec(),
        Some(b_revision),
    ));
    let first_task = tokio::spawn({
        let workspace = workspace.clone();
        async move {
            workspace
                .publish_batch(first, &CancellationToken::new())
                .await
        }
    });
    let second_task = tokio::spawn({
        let workspace = workspace.clone();
        async move {
            workspace
                .publish_batch(second, &CancellationToken::new())
                .await
        }
    });
    let first_result = first_task.await.expect("first task");
    let second_result = second_task.await.expect("second task");
    let winners = [&first_result, &second_result]
        .into_iter()
        .filter(|result| result.is_ok())
        .count();
    assert_eq!(winners, 1);
    let (a, b) = (disk(&directory, "a.xml"), disk(&directory, "b.xml"));
    assert!(
        (a.as_slice() == b"a1" && b.as_slice() == b"b1")
            || (a.as_slice() == b"a2" && b.as_slice() == b"b2"),
        "{a:?} {b:?}"
    );
    assert_eq!(record_count(&directory), 0);
}

#[tokio::test]
async fn concurrent_batches_on_disjoint_files_both_publish() {
    let (directory, _root, workspace) = temporary_project().await;
    let mut first = ProjectWriteBatch::new();
    first.push(ProjectChange::create(path("a.xml"), b"a".to_vec()));
    let mut second = ProjectWriteBatch::new();
    second.push(ProjectChange::create(path("b.xml"), b"b".to_vec()));
    let first_task = tokio::spawn({
        let workspace = workspace.clone();
        async move {
            workspace
                .publish_batch(first, &CancellationToken::new())
                .await
        }
    });
    let second_task = tokio::spawn({
        let workspace = workspace.clone();
        async move {
            workspace
                .publish_batch(second, &CancellationToken::new())
                .await
        }
    });
    first_task
        .await
        .expect("first task")
        .expect("first publish");
    second_task
        .await
        .expect("second task")
        .expect("second publish");
    assert_eq!(disk(&directory, "a.xml"), b"a");
    assert_eq!(disk(&directory, "b.xml"), b"b");
}

#[tokio::test]
async fn recovery_preserves_external_replacement_and_the_record() {
    let (directory, root, _workspace) = temporary_project().await;
    write_disk(&directory, "a.xml", b"a0");
    write_disk(&directory, "b.xml", b"b0");
    let mut batch = ProjectWriteBatch::new();
    batch.push(ProjectChange::write(
        path("a.xml"),
        b"a1".to_vec(),
        Some(revision_of(b"a0")),
    ));
    batch.push(ProjectChange::write(
        path("b.xml"),
        b"b1".to_vec(),
        Some(revision_of(b"b0")),
    ));
    let failing = Workspace::new(root).with_journal_fault(JournalFault::Apply { change: 1 });
    failing
        .publish_batch(batch, &CancellationToken::new())
        .await
        .expect_err("fault aborts publication");
    assert_eq!(disk(&directory, "a.xml"), b"a1");
    write_disk(&directory, "b.xml", b"external");
    let restarted_root = WorkspaceRoot::open(directory.path())
        .await
        .expect("reopen root");
    let restarted = Workspace::new(restarted_root);
    let report = restarted
        .recover_project(&CancellationToken::new())
        .await
        .expect("recover");
    assert!(!report.is_clean());
    assert_eq!(report.conflicts().len(), 1);
    assert!(matches!(
        &report.conflicts()[0],
        RecoveryConflict::Revision { path: conflict, .. } if conflict.as_str() == "b.xml"
    ));
    assert_eq!(disk(&directory, "a.xml"), b"a1");
    assert_eq!(disk(&directory, "b.xml"), b"external");
    assert_eq!(record_count(&directory), 1);
    let repeated = restarted
        .recover_project(&CancellationToken::new())
        .await
        .expect("second recovery");
    assert_eq!(repeated.conflicts().len(), 1);
    assert_eq!(disk(&directory, "b.xml"), b"external");
}

#[tokio::test]
async fn directory_manifest_is_stable_and_ignores_machine_state() {
    let (directory, _root, workspace) = temporary_project().await;
    write_disk(&directory, "docs/a.xml", b"a");
    write_disk(&directory, "docs/b.md", b"b");
    let first = workspace
        .directory_manifest(&CancellationToken::new())
        .await
        .expect("first manifest");
    let second = workspace
        .directory_manifest(&CancellationToken::new())
        .await
        .expect("second manifest");
    assert_eq!(first, second);
    assert!(first.entries().iter().all(|entry| {
        entry.path().as_str() != ".openflow" && !entry.path().as_str().starts_with(".openflow/")
    }));
    workspace
        .write_local_state(
            "project-1",
            json!({"lastCanvas": "main"}),
            None,
            &CancellationToken::new(),
        )
        .await
        .expect("write local state");
    let after_state = workspace
        .directory_manifest(&CancellationToken::new())
        .await
        .expect("manifest after state");
    assert_eq!(first, after_state);
    write_disk(&directory, "docs/c.xml", b"c");
    let changed = workspace
        .directory_manifest(&CancellationToken::new())
        .await
        .expect("changed manifest");
    assert_ne!(first.digest(), changed.digest());
    assert_eq!(changed.entries().len(), first.entries().len() + 1);
    let names = changed
        .entries()
        .iter()
        .map(|entry| entry.path().as_str().to_owned())
        .collect::<HashSet<_>>();
    assert!(names.contains("docs/c.xml"));
}

#[tokio::test]
async fn local_state_round_trip_identity_and_corruption() {
    let (directory, _root, workspace) = temporary_project().await;
    assert!(matches!(
        workspace
            .read_local_state("project-1", &CancellationToken::new())
            .await
            .expect("missing state"),
        LocalStateStatus::Missing
    ));
    let revision = workspace
        .write_local_state(
            "project-1",
            json!({"lastCanvas": "main", "viewport": {"x": 1}}),
            None,
            &CancellationToken::new(),
        )
        .await
        .expect("write state");
    let status = workspace
        .read_local_state("project-1", &CancellationToken::new())
        .await
        .expect("read state");
    assert!(matches!(status, LocalStateStatus::Current(_)));
    let LocalStateStatus::Current(state) = status else {
        return;
    };
    assert_eq!(state.project_id(), "project-1");
    assert_eq!(state.value()["lastCanvas"], "main");
    assert_eq!(state.revision(), &revision);
    let mismatched = workspace
        .read_local_state("project-2", &CancellationToken::new())
        .await
        .expect("mismatched state");
    assert!(matches!(
        mismatched,
        LocalStateStatus::ProjectMismatch { found: Some(found), .. } if found == "project-1"
    ));
    let conflict = workspace
        .write_local_state(
            "project-2",
            json!({"lastCanvas": "other"}),
            None,
            &CancellationToken::new(),
        )
        .await;
    assert!(matches!(conflict, Err(WorkspaceError::Conflict)));
    let stale = workspace
        .write_local_state(
            "project-1",
            json!({"lastCanvas": "other"}),
            Some(&revision_of(b"stale")),
            &CancellationToken::new(),
        )
        .await;
    assert!(matches!(stale, Err(WorkspaceError::Conflict)));
    let state_file = directory.path().join(".openflow/state.json");
    write_disk(&directory, ".openflow/state.json", b"not json");
    let corrupt = workspace
        .read_local_state("project-1", &CancellationToken::new())
        .await
        .expect("corrupt state");
    assert!(matches!(corrupt, LocalStateStatus::Corrupt { .. }));
    assert_eq!(
        std::fs::read(&state_file).expect("corrupt bytes"),
        b"not json"
    );
    let refused = workspace
        .write_local_state(
            "project-1",
            json!({"lastCanvas": "main"}),
            None,
            &CancellationToken::new(),
        )
        .await;
    assert!(matches!(refused, Err(WorkspaceError::Conflict)));
    assert_eq!(
        std::fs::read(&state_file).expect("corrupt bytes"),
        b"not json"
    );
    write_disk(
        &directory,
        ".openflow/state.json",
        b"{\"project_id\":\"project-1\"}",
    );
    let checked = workspace
        .read_checked(
            &path(".openflow/state.json"),
            &revision_of(b"stale"),
            &CancellationToken::new(),
        )
        .await;
    assert!(matches!(checked, Err(WorkspaceError::Conflict)));
}

#[tokio::test]
async fn project_registry_records_and_finds_project_ids() {
    let data = tempfile::tempdir().expect("data directory");
    let store = SettingsStore::open(data.path()).await.expect("settings");
    let registry = ProjectRegistry::new(store);
    let first = tempfile::tempdir().expect("first project");
    let second = tempfile::tempdir().expect("second project");
    let first_root = WorkspaceRoot::open(first.path()).await.expect("first root");
    let second_root = WorkspaceRoot::open(second.path())
        .await
        .expect("second root");
    let first_entry = registry
        .register_with_id(&first_root, "project-1", Some("First"), None)
        .await
        .expect("register first");
    assert_eq!(first_entry.project_id(), Some("project-1"));
    let second_entry = registry
        .register_with_id(&second_root, "project-2", Some("Second"), None)
        .await
        .expect("register second");
    assert_eq!(second_entry.project_id(), Some("project-2"));
    let matches = registry.projects_with_id("project-1").expect("find first");
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].directory(), first_root.path());
    let renamed = registry
        .rename(first_root.path(), "Renamed")
        .await
        .expect("rename");
    assert_eq!(renamed.project_id(), Some("project-1"));
    let copy = tempfile::tempdir().expect("copy project");
    let copy_root = WorkspaceRoot::open(copy.path()).await.expect("copy root");
    registry
        .register_with_id(&copy_root, "project-1", Some("Copy"), None)
        .await
        .expect("register copy");
    let copies = registry.projects_with_id("project-1").expect("find copies");
    assert_eq!(copies.len(), 2);
    assert!(
        registry
            .projects_with_id("missing")
            .expect("none")
            .is_empty()
    );
    assert!(matches!(
        registry.register_with_id(&copy_root, "", None, None).await,
        Err(WorkspaceError::InvalidName)
    ));
}

#[tokio::test]
async fn checked_write_is_rejected_after_external_change() {
    let (directory, _root, workspace) = temporary_project().await;
    write_disk(&directory, "a.xml", b"one");
    let revision = read_revision(&workspace, "a.xml").await;
    write_disk(&directory, "a.xml", b"two");
    let result = workspace
        .write(
            &path("a.xml"),
            b"three",
            WriteMode::Overwrite {
                expected: Some(revision),
            },
        )
        .await;
    assert!(matches!(result, Err(WorkspaceError::Conflict)));
    assert_eq!(disk(&directory, "a.xml"), b"two");
}
