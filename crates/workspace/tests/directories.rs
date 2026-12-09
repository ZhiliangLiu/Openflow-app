use std::os::unix::fs::MetadataExt;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use types::CancellationToken;
use workspace::DirectoryCursor;
use workspace::DirectoryIdentity;
use workspace::DirectoryPageRequest;
use workspace::Workspace;
use workspace::WorkspaceError;
use workspace::WorkspacePath;
use workspace::WorkspaceRoot;

fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("path")
}

fn mode(directory: &Path) -> u32 {
    std::fs::metadata(directory)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777
}

async fn temporary_workspace() -> (tempfile::TempDir, Workspace) {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = WorkspaceRoot::open(directory.path()).await.expect("root");
    (directory, Workspace::new(root))
}

#[tokio::test]
async fn open_or_create_builds_missing_parents_with_owner_only_mode() {
    let directory = tempfile::tempdir().expect("tempdir");
    let target = directory.path().join("data").join("nested");
    let root = WorkspaceRoot::open_or_create(&target).await.expect("root");
    assert!(root.path().is_dir());
    assert_eq!(mode(&directory.path().join("data")), 0o700);
    assert_eq!(mode(&target), 0o700);
    assert_eq!(mode(root.path()), 0o700);
}

#[tokio::test]
async fn open_or_create_rejects_symlink_leaf() {
    let directory = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("outside");
    let link = directory.path().join("link");
    std::os::unix::fs::symlink(outside.path(), &link).expect("link");
    assert!(matches!(
        WorkspaceRoot::open_or_create(&link).await,
        Err(WorkspaceError::Symlink)
    ));
}

#[tokio::test]
async fn open_directory_root_shares_coordinator() {
    let (directory, workspace) = temporary_workspace().await;
    workspace
        .create_directory(&path("assets"))
        .await
        .expect("create");
    workspace
        .write(
            &path("assets/one.txt"),
            b"one",
            workspace::WriteMode::CreateNew,
        )
        .await
        .expect("write");
    let root = workspace
        .open_directory_root(&path("assets"))
        .await
        .expect("root");
    assert_eq!(
        root.path(),
        directory
            .path()
            .canonicalize()
            .expect("canonical")
            .join("assets")
    );
    let child = Workspace::new(root.clone());
    let content = child
        .read(&path("one.txt"), &CancellationToken::new())
        .await
        .expect("read");
    assert_eq!(content.into_parts().0, b"one");
    let reopened = workspace
        .open_directory_root(&path("assets"))
        .await
        .expect("reopen");
    assert!(root.same_directory(&reopened));
}

#[tokio::test]
async fn read_limited_rejects_by_metadata() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::write(directory.path().join("asset.bin"), vec![1_u8; 10]).expect("write");
    assert!(matches!(
        workspace
            .read_limited(&path("asset.bin"), 4, &CancellationToken::new())
            .await,
        Err(WorkspaceError::FileTooLarge)
    ));
    let content = workspace
        .read_limited(&path("asset.bin"), 10, &CancellationToken::new())
        .await
        .expect("read");
    assert_eq!(content.into_parts().0.len(), 10);
}

#[tokio::test]
async fn list_page_caps_limit_at_fifty() {
    let (directory, workspace) = temporary_workspace().await;
    for index in 0..60 {
        std::fs::write(directory.path().join(format!("f{index:03}")), b"x").expect("file");
    }
    let page = workspace
        .list_page(
            &path(""),
            &DirectoryPageRequest::new(100),
            &CancellationToken::new(),
        )
        .await
        .expect("page");
    assert_eq!(page.entries().len(), 50);
    let cursor = page.next().expect("next").clone();
    let second = workspace
        .list_page(
            &path(""),
            &DirectoryPageRequest::new(100).with_cursor(cursor),
            &CancellationToken::new(),
        )
        .await
        .expect("second");
    assert_eq!(second.entries().len(), 10);
    assert!(second.next().is_none());
}

#[tokio::test]
async fn list_page_scan_cap_returns_cursor() {
    let (directory, workspace) = temporary_workspace().await;
    for index in 0..2100 {
        std::fs::write(directory.path().join(format!("f{index:04}")), b"x").expect("file");
    }
    let page = workspace
        .list_page(
            &path(""),
            &DirectoryPageRequest::new(50).with_query("needle"),
            &CancellationToken::new(),
        )
        .await
        .expect("page");
    assert!(page.entries().is_empty());
    let cursor = page.next().expect("next").clone();
    let second = workspace
        .list_page(
            &path(""),
            &DirectoryPageRequest::new(50)
                .with_query("needle")
                .with_cursor(cursor),
            &CancellationToken::new(),
        )
        .await
        .expect("second");
    assert!(second.entries().is_empty());
    assert!(second.next().is_none());
}

#[tokio::test]
async fn list_page_search_is_recursive_and_case_insensitive() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::create_dir_all(directory.path().join("Sub/Deep")).expect("dirs");
    std::fs::write(directory.path().join("Sub/Deep/Needle.TXT"), b"x").expect("file");
    std::fs::write(directory.path().join("other.txt"), b"x").expect("file");
    let page = workspace
        .list_page(
            &path(""),
            &DirectoryPageRequest::new(20).with_query("needle"),
            &CancellationToken::new(),
        )
        .await
        .expect("page");
    let entries = page
        .entries()
        .iter()
        .map(|entry| entry.path().as_str().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(entries, vec!["Sub/Deep/Needle.TXT".to_owned()]);
}

#[tokio::test]
async fn list_page_depth_cap_is_sixty_four() {
    let (directory, workspace) = temporary_workspace().await;
    let mut current = directory.path().to_path_buf();
    let mut relative = String::new();
    for level in 1..=64 {
        let name = format!("d{level}");
        current.push(&name);
        if relative.is_empty() {
            relative = name;
        } else {
            relative = format!("{relative}/{name}");
        }
        std::fs::create_dir(&current).expect("dir");
        if level == 63 || level == 64 {
            std::fs::write(current.join("target.txt"), b"x").expect("file");
        }
    }
    let page = workspace
        .list_page(
            &path(""),
            &DirectoryPageRequest::new(20).with_query("target"),
            &CancellationToken::new(),
        )
        .await
        .expect("page");
    let entries = page
        .entries()
        .iter()
        .map(|entry| entry.path().as_str().to_owned())
        .collect::<Vec<_>>();
    let deepest_included = format!("{}/target.txt", prefix_of(&relative, 63));
    assert_eq!(entries, vec![deepest_included]);
}

fn prefix_of(path: &str, segments: usize) -> String {
    path.split('/').take(segments).collect::<Vec<_>>().join("/")
}

#[tokio::test]
async fn list_page_cursor_survives_insertions_without_duplicates() {
    let (directory, workspace) = temporary_workspace().await;
    for name in ["a", "b", "c", "d"] {
        std::fs::write(directory.path().join(name), b"x").expect("file");
    }
    let first = workspace
        .list_page(
            &path(""),
            &DirectoryPageRequest::new(2),
            &CancellationToken::new(),
        )
        .await
        .expect("first");
    let first_names = names(&first);
    std::fs::write(directory.path().join("aa"), b"x").expect("insert before");
    std::fs::write(directory.path().join("bb"), b"x").expect("insert after");
    let mut all = first_names.clone();
    let mut cursor = first.next().expect("next").clone();
    loop {
        let page = workspace
            .list_page(
                &path(""),
                &DirectoryPageRequest::new(2).with_cursor(cursor.clone()),
                &CancellationToken::new(),
            )
            .await
            .expect("page");
        all.extend(names(&page));
        match page.next() {
            Some(next) => cursor = next.clone(),
            None => break,
        }
    }
    let unique = all.iter().collect::<std::collections::HashSet<_>>();
    assert_eq!(unique.len(), all.len());
    for name in ["a", "b", "bb", "c", "d"] {
        assert!(
            all.iter().any(|entry| entry.as_str() == name),
            "missing {name}"
        );
    }
    assert!(!all.iter().any(|entry| entry.as_str() == "aa"));
}

fn names(page: &workspace::DirectoryPage) -> Vec<String> {
    page.entries()
        .iter()
        .map(|entry| entry.path().as_str().to_owned())
        .collect()
}

#[tokio::test]
async fn list_page_cursor_with_other_query_is_stale() {
    let (directory, workspace) = temporary_workspace().await;
    for name in ["alpha.txt", "beta.txt", "gamma.txt"] {
        std::fs::write(directory.path().join(name), b"x").expect("file");
    }
    let page = workspace
        .list_page(
            &path(""),
            &DirectoryPageRequest::new(1).with_query("a"),
            &CancellationToken::new(),
        )
        .await
        .expect("page");
    let cursor = page.next().expect("next").clone();
    assert!(matches!(
        workspace
            .list_page(
                &path(""),
                &DirectoryPageRequest::new(1)
                    .with_query("b")
                    .with_cursor(cursor),
                &CancellationToken::new(),
            )
            .await,
        Err(WorkspaceError::StaleCursor)
    ));
}

#[tokio::test]
async fn prepare_deletion_expecting_rejects_replaced_directory() {
    let (directory, workspace) = temporary_workspace().await;
    let target = directory.path().join("target");
    std::fs::create_dir(&target).expect("dir");
    let metadata = std::fs::metadata(&target).expect("metadata");
    let identity = DirectoryIdentity::parse(&format!("{:x}:{:x}", metadata.dev(), metadata.ino()))
        .expect("identity");
    workspace
        .prepare_deletion_expecting(&path("target"), true, &identity)
        .await
        .expect("prepare");
    let replacement = directory.path().join("replacement");
    std::fs::create_dir(&replacement).expect("replacement");
    std::fs::remove_dir(&target).expect("remove");
    std::fs::rename(&replacement, &target).expect("rename");
    assert!(matches!(
        workspace
            .prepare_deletion_expecting(&path("target"), true, &identity)
            .await,
        Err(WorkspaceError::Conflict)
    ));
}

#[tokio::test]
async fn list_page_rejects_cursor_splitting_multibyte_utf8() {
    let (_directory, workspace) = temporary_workspace().await;
    let cursor = DirectoryCursor::parse("313ac3a9").expect("hex cursor");
    assert!(matches!(
        workspace
            .list_page(
                &path(""),
                &DirectoryPageRequest::new(20).with_cursor(cursor),
                &CancellationToken::new(),
            )
            .await,
        Err(WorkspaceError::StaleCursor)
    ));
}

#[tokio::test]
async fn list_page_search_does_not_drop_directory_at_scan_cap_boundary() {
    let (directory, workspace) = temporary_workspace().await;
    for index in 0..1999 {
        std::fs::write(directory.path().join(format!("f{index:04}")), b"x").expect("file");
    }
    let boundary_dir = directory.path().join("f1999_dir");
    std::fs::create_dir(&boundary_dir).expect("boundary dir");
    std::fs::write(boundary_dir.join("needle.txt"), b"x").expect("nested needle");
    std::fs::write(directory.path().join("f2000_needle.txt"), b"x").expect("after needle");

    let mut found = Vec::new();
    let mut cursor = None;
    let mut pages = 0_usize;
    loop {
        pages += 1;
        assert!(pages <= 10, "search pagination did not terminate");
        let mut request = DirectoryPageRequest::new(50).with_query("needle");
        if let Some(next) = cursor.take() {
            request = request.with_cursor(next);
        }
        let page = workspace
            .list_page(&path(""), &request, &CancellationToken::new())
            .await
            .expect("page");
        found.extend(names(&page));
        match page.next() {
            Some(next) => cursor = Some(next.clone()),
            None => break,
        }
    }
    assert_eq!(
        found,
        vec![
            "f1999_dir/needle.txt".to_owned(),
            "f2000_needle.txt".to_owned(),
        ]
    );
}

#[tokio::test]
async fn list_page_search_advances_cursor_past_scan_cap_after_match() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::write(directory.path().join("a_needle.txt"), b"x").expect("first match");
    for index in 0..2050 {
        std::fs::write(directory.path().join(format!("f{index:04}")), b"x").expect("file");
    }
    std::fs::write(directory.path().join("z_needle.txt"), b"x").expect("last match");

    let first = workspace
        .list_page(
            &path(""),
            &DirectoryPageRequest::new(50).with_query("needle"),
            &CancellationToken::new(),
        )
        .await
        .expect("first page");
    assert_eq!(names(&first), vec!["a_needle.txt".to_owned()]);
    let cursor = first.next().expect("cursor").clone();

    let second = workspace
        .list_page(
            &path(""),
            &DirectoryPageRequest::new(50)
                .with_query("needle")
                .with_cursor(cursor),
            &CancellationToken::new(),
        )
        .await
        .expect("second page");
    assert_eq!(names(&second), vec!["z_needle.txt".to_owned()]);
    assert!(second.next().is_none());
}
