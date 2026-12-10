use types::CancellationToken;
use workspace::CheckpointRequest;
use workspace::CommitId;
use workspace::PROJECT_GITIGNORE;
use workspace::RepositoryAuthor;
use workspace::RepositoryHistoryRequest;
use workspace::RepositoryInit;
use workspace::Workspace;
use workspace::WorkspaceError;
use workspace::WorkspacePath;
use workspace::WorkspaceRoot;

async fn temporary_project() -> (tempfile::TempDir, Workspace) {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = WorkspaceRoot::open(directory.path()).await.expect("root");
    let workspace = Workspace::new(root);
    (directory, workspace)
}

fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("path")
}

fn write_disk(directory: &tempfile::TempDir, name: &str, bytes: &[u8]) {
    let target = directory.path().join(name);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).expect("create fixture directory");
    }
    std::fs::write(target, bytes).expect("write fixture file");
}

fn cancel() -> CancellationToken {
    CancellationToken::new()
}

fn managed_entries(names: &[&str]) -> Vec<WorkspacePath> {
    names.iter().map(|name| path(name)).collect()
}

async fn initialize(
    workspace: &Workspace,
    entries: &[WorkspacePath],
) -> workspace::CheckpointSummary {
    workspace
        .init_repository(
            RepositoryInit::new().with_entries(entries.to_vec()),
            &cancel(),
        )
        .await
        .expect("initialize repository")
}

async fn checkpoint(
    workspace: &Workspace,
    message: &str,
    entries: &[WorkspacePath],
    expected: Option<CommitId>,
) -> Option<workspace::CheckpointSummary> {
    workspace
        .checkpoint_tree(
            CheckpointRequest::new(message)
                .with_entries(entries.to_vec())
                .with_expected_head(expected),
            &cancel(),
        )
        .await
        .expect("checkpoint")
}

#[tokio::test]
async fn initialization_commits_manifest_ignore_rules_and_canvas() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 2\n");
    write_disk(&directory, "canvases/main.json", b"{}\n");
    let entries = managed_entries(&["openflow.toml", "canvases/main.json"]);
    let summary = initialize(&workspace, &entries).await;
    assert_eq!(summary.message(), "Initialize project");
    assert_eq!(summary.file_count(), 3);

    let head = workspace
        .repository_head(&cancel())
        .await
        .expect("head")
        .expect("born");
    assert_eq!(&head, summary.commit());
    let head_file = std::fs::read_to_string(directory.path().join(".git/HEAD")).expect("HEAD file");
    assert_eq!(head_file.trim(), "ref: refs/heads/main");
    let ignore = std::fs::read_to_string(directory.path().join(".gitignore")).expect("gitignore");
    assert_eq!(ignore, PROJECT_GITIGNORE);

    let history = workspace
        .repository_history(RepositoryHistoryRequest::new(10), &cancel())
        .await
        .expect("history");
    assert_eq!(history.commits().len(), 1);
    assert_eq!(history.commits()[0].message(), "Initialize project");
    assert_eq!(history.commits()[0].title(), "Initialize project");
    assert_eq!(
        history.commits()[0].author(),
        &RepositoryAuthor::application()
    );

    let tree = workspace
        .repository_tree(summary.commit(), &cancel())
        .await
        .expect("tree");
    let paths = tree
        .iter()
        .map(|entry| entry.path().as_str().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        paths,
        vec![
            ".gitignore".to_owned(),
            "canvases/main.json".to_owned(),
            "openflow.toml".to_owned()
        ]
    );

    let blob = workspace
        .repository_blob(summary.commit(), &path("canvases/main.json"), &cancel())
        .await
        .expect("blob")
        .expect("present");
    assert_eq!(blob.bytes(), b"{}\n");

    let index = std::fs::read(directory.path().join(".git/index")).expect("index");
    for expected in [".gitignore", "canvases/main.json", "openflow.toml"] {
        assert!(
            index
                .windows(expected.len())
                .any(|window| window == expected.as_bytes()),
            "index is missing {expected}"
        );
    }
}

#[tokio::test]
async fn checkpoint_commits_changes_and_updates_only_commit_paths() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 2\n");
    write_disk(&directory, "canvases/main.json", b"{}\n");
    write_disk(&directory, "docs/a.xml", b"one");
    write_disk(&directory, "docs/deleted.md", b"gone");
    let initial_entries = managed_entries(&[
        "openflow.toml",
        "canvases/main.json",
        "docs/a.xml",
        "docs/deleted.md",
    ]);
    let initial = initialize(&workspace, &initial_entries).await;

    write_disk(&directory, "docs/a.xml", b"two");
    write_disk(&directory, "docs/b.md", b"# new\n");
    std::fs::remove_file(directory.path().join("docs/deleted.md")).expect("remove fixture");
    let entries = managed_entries(&[
        "openflow.toml",
        "canvases/main.json",
        "docs/a.xml",
        "docs/b.md",
    ]);
    let second = checkpoint(
        &workspace,
        "Checkpoint: edits",
        &entries,
        Some(initial.commit().clone()),
    )
    .await
    .expect("commit");

    assert_eq!(second.message(), "Checkpoint: edits");
    assert_eq!(second.file_count(), 5);
    let history = workspace
        .repository_history(RepositoryHistoryRequest::new(10), &cancel())
        .await
        .expect("history");
    assert_eq!(history.commits().len(), 2);
    assert_eq!(history.commits()[0].message(), "Checkpoint: edits");
    assert_eq!(history.commits()[1].message(), "Initialize project");

    let previous = workspace
        .repository_blob(initial.commit(), &path("docs/a.xml"), &cancel())
        .await
        .expect("previous blob")
        .expect("previous present");
    assert_eq!(previous.bytes(), b"one");
    let current = workspace
        .repository_blob(second.commit(), &path("docs/a.xml"), &cancel())
        .await
        .expect("current blob")
        .expect("current present");
    assert_eq!(current.bytes(), b"two");

    let previous_tree = workspace
        .repository_tree(initial.commit(), &cancel())
        .await
        .expect("previous tree");
    assert!(
        previous_tree
            .iter()
            .any(|entry| entry.path().as_str() == "docs/deleted.md")
    );
    let current_tree = workspace
        .repository_tree(second.commit(), &cancel())
        .await
        .expect("current tree");
    let paths = current_tree
        .iter()
        .map(|entry| entry.path().as_str().to_owned())
        .collect::<Vec<_>>();
    assert!(paths.contains(&"docs/b.md".to_owned()));
    assert!(!paths.contains(&"docs/deleted.md".to_owned()));

    let index = std::fs::read(directory.path().join(".git/index")).expect("index");
    assert!(
        index
            .windows(b"docs/b.md".len())
            .any(|window| window == b"docs/b.md")
    );
    assert!(
        !index
            .windows(b"docs/deleted.md".len())
            .any(|window| window == b"docs/deleted.md")
    );

    let repeated = checkpoint(
        &workspace,
        "Checkpoint: unchanged",
        &entries,
        Some(second.commit().clone()),
    )
    .await;
    assert!(repeated.is_none());
    let history = workspace
        .repository_history(RepositoryHistoryRequest::new(10), &cancel())
        .await
        .expect("history");
    assert_eq!(history.commits().len(), 2);
}

#[tokio::test]
async fn external_index_lock_blocks_the_checkpoint() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 2\n");
    let entries = managed_entries(&["openflow.toml"]);
    let initial = initialize(&workspace, &entries).await;

    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    std::fs::write(directory.path().join(".git/index.lock"), b"").expect("index lock");
    let error = workspace
        .checkpoint_tree(
            CheckpointRequest::new("Checkpoint: locked")
                .with_entries(entries.clone())
                .with_expected_head(Some(initial.commit().clone())),
            &cancel(),
        )
        .await
        .expect_err("lock must block");
    assert!(matches!(error, WorkspaceError::Busy), "{error:?}");

    std::fs::remove_file(directory.path().join(".git/index.lock")).expect("remove lock");
    let committed = checkpoint(
        &workspace,
        "Checkpoint: unlocked",
        &entries,
        Some(initial.commit().clone()),
    )
    .await
    .expect("commit after lock");
    assert_eq!(committed.file_count(), 2);
}

#[tokio::test]
async fn ignore_rules_and_size_limits_keep_binaries_out() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 2\n");
    write_disk(&directory, "docs/a.md", b"# text\n");
    write_disk(&directory, "docs/image.png", b"\x89PNG\r\n\x1a\n");
    write_disk(&directory, "media/imports/clip.mp4", b"binary");
    write_disk(&directory, ".openflow/state.json", b"{}");
    write_disk(&directory, "notes.txt", b"unmanaged");
    write_disk(&directory, "docs/invalid.md", b"\xff\xfe");
    let oversized = vec![b'a'; 2 * 1024 * 1024 + 1];
    write_disk(&directory, "docs/oversized.md", &oversized);
    let entries = managed_entries(&[
        "openflow.toml",
        "docs/a.md",
        "docs/image.png",
        "media/imports/clip.mp4",
        ".openflow/state.json",
        "notes.txt",
        "docs/invalid.md",
        "docs/oversized.md",
    ]);
    let summary = initialize(&workspace, &entries).await;
    assert_eq!(summary.file_count(), 3);

    let tree = workspace
        .repository_tree(summary.commit(), &cancel())
        .await
        .expect("tree");
    let paths = tree
        .iter()
        .map(|entry| entry.path().as_str().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        paths,
        vec![
            ".gitignore".to_owned(),
            "docs/a.md".to_owned(),
            "openflow.toml".to_owned()
        ]
    );
    assert!(PROJECT_GITIGNORE.contains("/media/"));
    assert!(PROJECT_GITIGNORE.contains("*.3[gG][pP]"));
}

#[tokio::test]
async fn history_pages_from_the_head_cursor() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 2\n");
    let entries = managed_entries(&["openflow.toml"]);
    let initial = initialize(&workspace, &entries).await;
    let mut head = initial.commit().clone();
    for index in 0..3 {
        write_disk(
            &directory,
            "openflow.toml",
            format!("schema_version = {}\n", index + 3).as_bytes(),
        );
        let summary = checkpoint(
            &workspace,
            &format!("Checkpoint: {index}"),
            &entries,
            Some(head),
        )
        .await
        .expect("commit");
        head = summary.commit().clone();
    }

    let first_page = workspace
        .repository_history(RepositoryHistoryRequest::new(2), &cancel())
        .await
        .expect("first page");
    assert_eq!(first_page.commits().len(), 2);
    assert_eq!(first_page.commits()[0].message(), "Checkpoint: 2");
    assert_eq!(first_page.commits()[1].message(), "Checkpoint: 1");
    let cursor = first_page.next().expect("next cursor").clone();
    let second_page = workspace
        .repository_history(
            RepositoryHistoryRequest::new(2).with_after(cursor),
            &cancel(),
        )
        .await
        .expect("second page");
    assert_eq!(second_page.commits().len(), 2);
    assert_eq!(second_page.commits()[0].message(), "Checkpoint: 0");
    assert_eq!(second_page.commits()[1].message(), "Initialize project");
    assert!(second_page.next().is_none());

    let stale = CommitId::parse(&"0".repeat(40)).expect("stale id");
    let error = workspace
        .repository_history(
            RepositoryHistoryRequest::new(2).with_after(stale),
            &cancel(),
        )
        .await
        .expect_err("stale cursor");
    assert!(matches!(error, WorkspaceError::StaleCursor), "{error:?}");
}

#[tokio::test]
async fn conflict_states_are_reported_before_writing() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 2\n");
    let entries = managed_entries(&["openflow.toml"]);
    let initial = initialize(&workspace, &entries).await;

    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    let error = workspace
        .checkpoint_tree(
            CheckpointRequest::new("Checkpoint: wrong head")
                .with_entries(entries.clone())
                .with_expected_head(None),
            &cancel(),
        )
        .await
        .expect_err("head mismatch");
    assert!(matches!(error, WorkspaceError::Conflict), "{error:?}");

    std::fs::write(directory.path().join(".git/MERGE_HEAD"), b"0".repeat(40)).expect("merge head");
    let error = workspace
        .checkpoint_tree(
            CheckpointRequest::new("Checkpoint: merging")
                .with_entries(entries.clone())
                .with_expected_head(Some(initial.commit().clone())),
            &cancel(),
        )
        .await
        .expect_err("merge conflict");
    assert!(matches!(error, WorkspaceError::Conflict), "{error:?}");
    std::fs::remove_file(directory.path().join(".git/MERGE_HEAD")).expect("remove merge head");

    let record = directory
        .path()
        .join(".openflow/journal/00000000-0000-4000-8000-000000000000");
    std::fs::create_dir_all(&record).expect("journal record");
    let error = workspace
        .checkpoint_tree(
            CheckpointRequest::new("Checkpoint: recovering")
                .with_entries(entries.clone())
                .with_expected_head(Some(initial.commit().clone())),
            &cancel(),
        )
        .await
        .expect_err("pending recovery");
    assert!(matches!(error, WorkspaceError::Conflict), "{error:?}");
    std::fs::remove_dir_all(directory.path().join(".openflow/journal")).expect("remove journal");

    let committed = checkpoint(
        &workspace,
        "Checkpoint: clean",
        &entries,
        Some(initial.commit().clone()),
    )
    .await
    .expect("clean checkpoint");
    assert_eq!(committed.message(), "Checkpoint: clean");
}

#[tokio::test]
async fn commit_identity_comes_from_the_request() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 2\n");
    let entries = managed_entries(&["openflow.toml"]);
    let initial = initialize(&workspace, &entries).await;
    write_disk(&directory, "openflow.toml", b"schema_version = 4\n");
    workspace
        .checkpoint_tree(
            CheckpointRequest::new("Checkpoint: identity")
                .with_entries(entries.clone())
                .with_expected_head(Some(initial.commit().clone()))
                .with_author(RepositoryAuthor::new("Lin", "lin@example.com")),
            &cancel(),
        )
        .await
        .expect("commit");
    let history = workspace
        .repository_history(RepositoryHistoryRequest::new(1), &cancel())
        .await
        .expect("history");
    let author = history.commits()[0].author();
    assert_eq!(author.name(), "Lin");
    assert_eq!(author.email(), "lin@example.com");
}
