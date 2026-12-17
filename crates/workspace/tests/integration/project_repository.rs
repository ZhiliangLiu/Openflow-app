use gix::bstr::ByteSlice;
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
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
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
    assert_eq!(tree[1].size(), 3);
    assert_eq!(summary.commit().short().len(), 7);
    let missing = workspace
        .repository_blob(summary.commit(), &path("docs/missing.md"), &cancel())
        .await
        .expect("missing blob");
    assert!(missing.is_none());
    let unmanaged = workspace
        .repository_blob(summary.commit(), &path("media/imports/clip.png"), &cancel())
        .await
        .expect("unmanaged blob");
    assert!(unmanaged.is_none());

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
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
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
        "docs/deleted.md",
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
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    let entries = managed_entries(&["openflow.toml"]);
    let initial = initialize(&workspace, &entries).await;

    write_disk(&directory, "openflow.toml", b"schema_version = 4\n");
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
    std::fs::write(directory.path().join(".git/HEAD.lock"), b"").expect("head lock");
    let error = workspace
        .checkpoint_tree(
            CheckpointRequest::new("Checkpoint: head locked")
                .with_entries(entries.clone())
                .with_expected_head(Some(initial.commit().clone())),
            &cancel(),
        )
        .await
        .expect_err("head lock must block");
    assert!(matches!(error, WorkspaceError::Busy), "{error:?}");
    std::fs::remove_file(directory.path().join(".git/HEAD.lock")).expect("remove head lock");

    std::fs::write(directory.path().join(".git/refs/heads/main.lock"), b"").expect("ref lock");
    let error = workspace
        .checkpoint_tree(
            CheckpointRequest::new("Checkpoint: ref locked")
                .with_entries(entries.clone())
                .with_expected_head(Some(initial.commit().clone())),
            &cancel(),
        )
        .await
        .expect_err("ref lock must block");
    assert!(matches!(error, WorkspaceError::Busy), "{error:?}");
    std::fs::remove_file(directory.path().join(".git/refs/heads/main.lock"))
        .expect("remove ref lock");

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
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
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
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    let entries = managed_entries(&["openflow.toml"]);
    let initial = initialize(&workspace, &entries).await;
    let mut head = initial.commit().clone();
    for index in 0..3 {
        write_disk(
            &directory,
            "openflow.toml",
            format!("schema_version = {}\n", index + 4).as_bytes(),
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
    assert!(CommitId::parse(&"0".repeat(39)).is_err());
    assert!(CommitId::parse(&"0".repeat(41)).is_err());
    assert!(CommitId::parse(&"g".repeat(40)).is_err());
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
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    let entries = managed_entries(&["openflow.toml"]);
    let initial = initialize(&workspace, &entries).await;

    let error = workspace
        .checkpoint_tree(
            CheckpointRequest::new("   ")
                .with_entries(entries.clone())
                .with_expected_head(Some(initial.commit().clone())),
            &cancel(),
        )
        .await
        .expect_err("blank message");
    assert!(matches!(error, WorkspaceError::InvalidName), "{error:?}");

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
    std::fs::write(record.join("commit"), b"commit").expect("journal commit");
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

    write_disk(&directory, "openflow.toml", b"schema_version = 4\n");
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
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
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

    write_disk(&directory, "openflow.toml", b"schema_version = 5\n");
    let error = workspace
        .checkpoint_tree(
            CheckpointRequest::new("Checkpoint: bad author")
                .with_entries(entries)
                .with_expected_head(Some(history.commits()[0].id().clone()))
                .with_author(RepositoryAuthor::new("Bad\nName", "lin@example.com")),
            &cancel(),
        )
        .await
        .expect_err("invalid author");
    assert!(matches!(error, WorkspaceError::InvalidName), "{error:?}");
}

#[tokio::test]
async fn checkpoint_only_rewrites_listed_paths() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    write_disk(&directory, "docs/a.md", b"a one\n");
    write_disk(&directory, "docs/b.md", b"b one\n");
    let entries = managed_entries(&["openflow.toml", "docs/a.md", "docs/b.md"]);
    let initial = initialize(&workspace, &entries).await;

    write_disk(&directory, "docs/a.md", b"a two\n");
    write_disk(&directory, "docs/b.md", b"b two\n");
    let updated = checkpoint(
        &workspace,
        "Checkpoint: one file",
        &managed_entries(&["docs/a.md"]),
        Some(initial.commit().clone()),
    )
    .await
    .expect("listed file commit");

    let listed = workspace
        .repository_blob(updated.commit(), &path("docs/a.md"), &cancel())
        .await
        .expect("listed blob")
        .expect("listed present");
    assert_eq!(listed.bytes(), b"a two\n");
    let unlisted = workspace
        .repository_blob(updated.commit(), &path("docs/b.md"), &cancel())
        .await
        .expect("unlisted blob")
        .expect("unlisted present");
    assert_eq!(unlisted.bytes(), b"b one\n");

    write_disk(&directory, "docs/a.md", b"\xff\xfe");
    let skipped = checkpoint(
        &workspace,
        "Checkpoint: binary",
        &managed_entries(&["docs/a.md"]),
        Some(updated.commit().clone()),
    )
    .await;
    assert!(skipped.is_none());
    let preserved = workspace
        .repository_blob(updated.commit(), &path("docs/a.md"), &cancel())
        .await
        .expect("preserved blob")
        .expect("preserved present");
    assert_eq!(preserved.bytes(), b"a two\n");

    std::fs::remove_file(directory.path().join("docs/b.md")).expect("remove fixture");
    let deleted = checkpoint(
        &workspace,
        "Checkpoint: delete",
        &managed_entries(&["docs/b.md"]),
        Some(updated.commit().clone()),
    )
    .await
    .expect("delete commit");
    let tree = workspace
        .repository_tree(deleted.commit(), &cancel())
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
}

#[tokio::test]
async fn initialization_rejects_an_existing_repository() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    let entries = managed_entries(&["openflow.toml"]);
    initialize(&workspace, &entries).await;
    let error = workspace
        .init_repository(
            RepositoryInit::new().with_entries(entries.clone()),
            &cancel(),
        )
        .await
        .expect_err("existing repository");
    assert!(matches!(error, WorkspaceError::AlreadyExists), "{error:?}");
}

#[tokio::test]
async fn initialization_rejects_missing_entries() {
    let (_directory, workspace) = temporary_project().await;
    let entries = managed_entries(&["openflow.toml"]);
    let error = workspace
        .init_repository(RepositoryInit::new().with_entries(entries), &cancel())
        .await
        .expect_err("missing manifest");
    assert!(matches!(error, WorkspaceError::NotFound), "{error:?}");
}

#[tokio::test]
async fn concurrent_initialization_creates_one_repository() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    let entries = managed_entries(&["openflow.toml"]);
    let token = cancel();
    let (first, second) = tokio::join!(
        workspace.init_repository(RepositoryInit::new().with_entries(entries.clone()), &token),
        workspace.init_repository(RepositoryInit::new().with_entries(entries), &token)
    );
    assert!(first.is_err() ^ second.is_err());
    let failure = if first.is_err() {
        first.expect_err("first initialization")
    } else {
        second.expect_err("second initialization")
    };
    assert!(
        matches!(failure, WorkspaceError::AlreadyExists),
        "{failure:?}"
    );
    let history = workspace
        .repository_history(RepositoryHistoryRequest::new(10), &cancel())
        .await
        .expect("history");
    assert_eq!(history.commits().len(), 1);
}

#[tokio::test]
async fn cancelled_initialization_writes_nothing() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    let entries = managed_entries(&["openflow.toml"]);
    let token = cancel();
    token.cancel();
    let error = workspace
        .init_repository(RepositoryInit::new().with_entries(entries), &token)
        .await
        .expect_err("cancelled initialization");
    assert!(matches!(error, WorkspaceError::Cancelled), "{error:?}");
    assert!(!directory.path().join(".git").exists());
    let error = workspace
        .repository_head(&cancel())
        .await
        .expect_err("missing repository");
    assert!(matches!(error, WorkspaceError::NotFound), "{error:?}");
}

#[tokio::test]
async fn unicode_text_and_paths_round_trip() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "docs/客栈.md", "# 客栈\n".as_bytes());
    let entries = managed_entries(&["docs/客栈.md"]);
    let summary = initialize(&workspace, &entries).await;
    let blob = workspace
        .repository_blob(summary.commit(), &path("docs/客栈.md"), &cancel())
        .await
        .expect("unicode blob")
        .expect("unicode present");
    assert_eq!(blob.bytes(), "# 客栈\n".as_bytes());
    let tree = workspace
        .repository_tree(summary.commit(), &cancel())
        .await
        .expect("unicode tree");
    assert!(
        tree.iter()
            .any(|entry| entry.path().as_str() == "docs/客栈.md")
    );
}

fn stage_checkpoint_blob(directory: &tempfile::TempDir, relative_path: &str) {
    let repository =
        gix::open_opts(directory.path(), gix::open::Options::isolated()).expect("open repository");
    let blob = repository
        .write_blob(b"staged\n")
        .expect("write staged blob")
        .detach();
    let mut index = repository.open_index().expect("open index");
    for (entry, path) in index.entries_mut_with_paths() {
        if path.to_str().is_ok_and(|text| text == relative_path) {
            entry.id = blob;
        }
    }
    index
        .write(
            gix::index::write::Options::default(),
            gix::fs::SharedPermissions::Umask,
        )
        .expect("write index");
}

fn head_tree(directory: &tempfile::TempDir) -> String {
    let repository =
        gix::open_opts(directory.path(), gix::open::Options::isolated()).expect("open repository");
    let head = repository.head_id().expect("head").detach();
    repository
        .find_commit(head)
        .expect("head commit")
        .tree_id()
        .expect("head tree")
        .detach()
        .to_string()
}

fn index_entries(directory: &tempfile::TempDir) -> std::collections::BTreeMap<String, String> {
    let repository =
        gix::open_opts(directory.path(), gix::open::Options::isolated()).expect("open repository");
    let index = repository.open_index().expect("open index");
    let state: &gix::index::State = &index;
    state
        .entries()
        .iter()
        .filter_map(|entry| {
            entry
                .path(state)
                .to_str()
                .ok()
                .map(|path| (path.to_owned(), entry.id.to_string()))
        })
        .collect()
}

fn write_checkpoint_marker(
    directory: &tempfile::TempDir,
    head_before: &str,
    head_after: &str,
    tree: &str,
) {
    let repository =
        gix::open_opts(directory.path(), gix::open::Options::isolated()).expect("open repository");
    let index = repository.open_index().expect("open index");
    let state: &gix::index::State = &index;
    let mut hasher = blake3::Hasher::new();
    for entry in state.entries() {
        let entry_path: &[u8] = entry.path(state).as_ref();
        hasher.update(entry_path);
        hasher.update(&[0]);
        hasher.update(&entry.mode.bits().to_le_bytes());
        hasher.update(entry.id.as_slice());
        hasher.update(&entry.stage_raw().to_le_bytes());
    }
    let marker = serde_json::json!({
        "version": 1,
        "head_before": head_before,
        "head_after": head_after,
        "tree": tree,
        "index_before": hasher.finalize().to_hex().to_string(),
    });
    std::fs::write(
        directory.path().join(".git/openflow-checkpoint"),
        serde_json::to_vec(&marker).expect("checkpoint marker"),
    )
    .expect("write checkpoint marker");
}

fn refresh_index_stat(directory: &tempfile::TempDir) {
    let repository =
        gix::open_opts(directory.path(), gix::open::Options::isolated()).expect("open repository");
    let mut index = repository.open_index().expect("open index");
    for (entry, path) in index.entries_mut_with_paths() {
        let Ok(text) = path.to_str() else {
            continue;
        };
        entry.stat = gix::index::fs::Metadata::from_path_no_follow(&directory.path().join(text))
            .ok()
            .and_then(|metadata| gix::index::entry::Stat::from_fs(&metadata).ok())
            .unwrap_or_default();
    }
    index
        .write(
            gix::index::write::Options::default(),
            gix::fs::SharedPermissions::Umask,
        )
        .expect("write index");
}

#[tokio::test]
async fn staged_changes_block_the_checkpoint() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    let entries = managed_entries(&["openflow.toml"]);
    let initial = initialize(&workspace, &entries).await;

    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    stage_checkpoint_blob(&directory, "openflow.toml");
    let error = workspace
        .checkpoint_tree(
            CheckpointRequest::new("Checkpoint: staged")
                .with_entries(entries)
                .with_expected_head(Some(initial.commit().clone())),
            &cancel(),
        )
        .await
        .expect_err("staged change must block");
    assert!(matches!(error, WorkspaceError::Conflict), "{error:?}");
}

#[tokio::test]
async fn interrupted_index_update_is_repaired() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    let entries = managed_entries(&["openflow.toml"]);
    let initial = initialize(&workspace, &entries).await;
    let index_before = std::fs::read(directory.path().join(".git/index")).expect("index");

    write_disk(&directory, "openflow.toml", b"schema_version = 4\n");
    let committed = checkpoint(
        &workspace,
        "Checkpoint: committed",
        &entries,
        Some(initial.commit().clone()),
    )
    .await
    .expect("checkpoint");
    let tree = head_tree(&directory);
    std::fs::write(directory.path().join(".git/index"), &index_before)
        .expect("restore interrupted index");
    write_checkpoint_marker(
        &directory,
        initial.commit().as_str(),
        committed.commit().as_str(),
        &tree,
    );

    let repaired = checkpoint(
        &workspace,
        "Checkpoint: repaired",
        &entries,
        Some(committed.commit().clone()),
    )
    .await;
    assert!(repaired.is_none());
    assert!(!directory.path().join(".git/openflow-checkpoint").exists());
    let repository =
        gix::open_opts(directory.path(), gix::open::Options::isolated()).expect("open repository");
    let expected = repository
        .write_blob(b"schema_version = 4\n")
        .expect("expected blob")
        .detach()
        .to_string();
    assert_eq!(
        index_entries(&directory).get("openflow.toml"),
        Some(&expected)
    );
}

#[tokio::test]
async fn a_stat_refresh_after_an_interrupted_checkpoint_is_repaired() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    let entries = managed_entries(&["openflow.toml"]);
    let initial = initialize(&workspace, &entries).await;
    let index_before = std::fs::read(directory.path().join(".git/index")).expect("index");

    write_disk(&directory, "openflow.toml", b"schema_version = 4\n");
    let committed = checkpoint(
        &workspace,
        "Checkpoint: committed",
        &entries,
        Some(initial.commit().clone()),
    )
    .await
    .expect("checkpoint");
    let tree = head_tree(&directory);
    std::fs::write(directory.path().join(".git/index"), &index_before)
        .expect("restore interrupted index");
    write_checkpoint_marker(
        &directory,
        initial.commit().as_str(),
        committed.commit().as_str(),
        &tree,
    );
    std::fs::File::options()
        .write(true)
        .open(directory.path().join("openflow.toml"))
        .expect("open manifest")
        .set_times(std::fs::FileTimes::new().set_modified(
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000),
        ))
        .expect("set manifest times");
    refresh_index_stat(&directory);
    let refreshed = std::fs::read(directory.path().join(".git/index")).expect("refreshed index");
    assert_ne!(
        refreshed, index_before,
        "the stat refresh must rewrite the index"
    );

    let repaired = checkpoint(
        &workspace,
        "Checkpoint: repaired",
        &entries,
        Some(committed.commit().clone()),
    )
    .await;
    assert!(repaired.is_none());
    assert!(!directory.path().join(".git/openflow-checkpoint").exists());
    let repository =
        gix::open_opts(directory.path(), gix::open::Options::isolated()).expect("open repository");
    let expected = repository
        .write_blob(b"schema_version = 4\n")
        .expect("expected blob")
        .detach()
        .to_string();
    assert_eq!(
        index_entries(&directory).get("openflow.toml"),
        Some(&expected)
    );
}

#[tokio::test]
async fn staged_changes_after_an_interrupted_checkpoint_are_preserved() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    let entries = managed_entries(&["openflow.toml"]);
    let initial = initialize(&workspace, &entries).await;
    let index_before = std::fs::read(directory.path().join(".git/index")).expect("index");

    write_disk(&directory, "openflow.toml", b"schema_version = 4\n");
    let committed = checkpoint(
        &workspace,
        "Checkpoint: committed",
        &entries,
        Some(initial.commit().clone()),
    )
    .await
    .expect("checkpoint");
    let tree = head_tree(&directory);
    std::fs::write(directory.path().join(".git/index"), &index_before)
        .expect("restore interrupted index");
    write_checkpoint_marker(
        &directory,
        initial.commit().as_str(),
        committed.commit().as_str(),
        &tree,
    );
    stage_checkpoint_blob(&directory, "openflow.toml");

    let error = workspace
        .checkpoint_tree(
            CheckpointRequest::new("Checkpoint: staged after crash")
                .with_entries(entries)
                .with_expected_head(Some(committed.commit().clone())),
            &cancel(),
        )
        .await
        .expect_err("staged change must block");
    assert!(matches!(error, WorkspaceError::Conflict), "{error:?}");
    let repository =
        gix::open_opts(directory.path(), gix::open::Options::isolated()).expect("open repository");
    let staged = repository
        .write_blob(b"staged\n")
        .expect("staged blob")
        .detach()
        .to_string();
    assert_eq!(
        index_entries(&directory).get("openflow.toml"),
        Some(&staged)
    );
}

#[tokio::test]
async fn detached_head_blocks_the_checkpoint() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    let entries = managed_entries(&["openflow.toml"]);
    let initial = initialize(&workspace, &entries).await;

    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    std::fs::write(
        directory.path().join(".git/HEAD"),
        format!("{}\n", initial.commit().as_str()),
    )
    .expect("detach head");
    let error = workspace
        .checkpoint_tree(
            CheckpointRequest::new("Checkpoint: detached")
                .with_entries(entries)
                .with_expected_head(Some(initial.commit().clone())),
            &cancel(),
        )
        .await
        .expect_err("detached head must block");
    assert!(matches!(error, WorkspaceError::Conflict), "{error:?}");
}

#[tokio::test]
async fn cancelled_checkpoint_preserves_the_head() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    let entries = managed_entries(&["openflow.toml"]);
    let initial = initialize(&workspace, &entries).await;

    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    let cancelled = cancel();
    cancelled.cancel();
    let error = workspace
        .checkpoint_tree(
            CheckpointRequest::new("Checkpoint: cancelled")
                .with_entries(entries)
                .with_expected_head(Some(initial.commit().clone())),
            &cancelled,
        )
        .await
        .expect_err("cancelled checkpoint");
    assert!(matches!(error, WorkspaceError::Cancelled), "{error:?}");
    let head = workspace
        .repository_head(&cancel())
        .await
        .expect("head")
        .expect("born");
    assert_eq!(&head, initial.commit());
}

#[tokio::test]
async fn nested_repository_files_are_not_committed() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    write_disk(&directory, "entities/sub/.git", b"gitdir: elsewhere\n");
    write_disk(&directory, "entities/sub/doc.xml", b"<doc/>\n");
    let entries = managed_entries(&["openflow.toml", "entities/sub/doc.xml"]);
    let summary = initialize(&workspace, &entries).await;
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
        vec![".gitignore".to_owned(), "openflow.toml".to_owned()]
    );
}

#[tokio::test]
async fn history_pages_stay_on_the_pinned_head() {
    let (directory, workspace) = temporary_project().await;
    write_disk(&directory, "openflow.toml", b"schema_version = 3\n");
    let entries = managed_entries(&["openflow.toml"]);
    let initial = initialize(&workspace, &entries).await;
    write_disk(&directory, "openflow.toml", b"schema_version = 4\n");
    let first = checkpoint(
        &workspace,
        "Checkpoint: 0",
        &entries,
        Some(initial.commit().clone()),
    )
    .await
    .expect("first checkpoint");
    write_disk(&directory, "openflow.toml", b"schema_version = 5\n");
    let second = checkpoint(
        &workspace,
        "Checkpoint: 1",
        &entries,
        Some(first.commit().clone()),
    )
    .await
    .expect("second checkpoint");
    write_disk(&directory, "openflow.toml", b"schema_version = 6\n");
    checkpoint(
        &workspace,
        "Checkpoint: 2",
        &entries,
        Some(second.commit().clone()),
    )
    .await
    .expect("third checkpoint");

    let latest = workspace
        .repository_history(RepositoryHistoryRequest::new(1), &cancel())
        .await
        .expect("latest history");
    assert_eq!(latest.commits()[0].message(), "Checkpoint: 2");

    let pinned = workspace
        .repository_history(
            RepositoryHistoryRequest::new(1).with_head(second.commit().clone()),
            &cancel(),
        )
        .await
        .expect("pinned history");
    assert_eq!(pinned.commits()[0].message(), "Checkpoint: 1");
    let cursor = pinned.next().expect("pinned cursor").clone();
    let next = workspace
        .repository_history(
            RepositoryHistoryRequest::new(1)
                .with_head(second.commit().clone())
                .with_after(cursor),
            &cancel(),
        )
        .await
        .expect("pinned next page");
    assert_eq!(next.commits()[0].message(), "Checkpoint: 0");

    let unknown = CommitId::parse(&"1".repeat(40)).expect("unknown id");
    let error = workspace
        .repository_history(
            RepositoryHistoryRequest::new(1).with_head(unknown),
            &cancel(),
        )
        .await
        .expect_err("unknown pin");
    assert!(matches!(error, WorkspaceError::StaleCursor), "{error:?}");
}
