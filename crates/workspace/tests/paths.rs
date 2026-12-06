use std::os::unix::fs::symlink;

use types::CancellationToken;
use workspace::Workspace;
use workspace::WorkspaceError;
use workspace::WorkspacePath;
use workspace::WorkspaceRoot;

#[tokio::test]
async fn portable_paths_and_root_semantics() {
    assert_eq!(
        WorkspacePath::parse("画布/文件.json")
            .expect("valid")
            .as_str(),
        "画布/文件.json"
    );
    assert_eq!(WorkspacePath::parse("").expect("root").as_str(), "");
    assert_eq!(
        WorkspacePath::parse("a/b")
            .expect("path")
            .parent()
            .expect("parent")
            .as_str(),
        "a"
    );
    assert_eq!(
        WorkspacePath::parse("a")
            .expect("path")
            .join("b")
            .expect("join")
            .as_str(),
        "a/b"
    );
    for invalid in [
        "/a", "a/", "a//b", "..", "a/../b", "a\\b", "C:/a", "a:b", "CON", "con.txt", "LPT9.txt",
        "CONIN$", "a.", "a ",
    ] {
        assert!(
            WorkspacePath::parse(invalid).is_err(),
            "accepted {invalid:?}"
        );
    }
    assert!(WorkspacePath::parse(&"a".repeat(256)).is_err());
}

#[tokio::test]
async fn opens_root_by_identity() {
    let directory = tempfile::tempdir().expect("tempdir");
    let canonical = std::fs::canonicalize(directory.path()).expect("canonical");
    let first = WorkspaceRoot::open(directory.path()).await.expect("root");
    let second = WorkspaceRoot::open(&canonical).await.expect("root");
    assert!(first.same_directory(&second));
    assert_eq!(first.path(), canonical);

    let alias = directory.path().with_extension("alias");
    symlink(directory.path(), &alias).expect("alias");
    let third = WorkspaceRoot::open(&alias).await.expect("alias root");
    assert!(first.same_directory(&third));
    std::fs::remove_file(&alias).expect("remove alias");
}

#[test]
fn ambiguous_alias_error_code_is_stable() {
    assert_eq!(
        WorkspaceError::AmbiguousAlias.code().as_str(),
        "workspace.ambiguous_alias"
    );
}

#[tokio::test]
async fn rejects_linked_components() {
    let directory = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("outside");
    let root = WorkspaceRoot::open(directory.path()).await.expect("root");
    let workspace = Workspace::new(root);

    symlink(outside.path(), directory.path().join("link")).expect("link");
    let leaf = WorkspacePath::parse("link").expect("path");
    assert!(matches!(
        workspace.stat(&leaf).await,
        Err(WorkspaceError::Symlink)
    ));
    assert!(matches!(
        workspace.read(&leaf, &CancellationToken::new()).await,
        Err(WorkspaceError::Symlink)
    ));
    assert!(matches!(
        workspace.list(&leaf).await,
        Err(WorkspaceError::Symlink)
    ));
    assert!(matches!(
        workspace
            .write(&leaf, b"value", workspace::WriteMode::CreateNew)
            .await,
        Err(WorkspaceError::Symlink)
    ));

    std::fs::create_dir(directory.path().join("dir")).expect("dir");
    symlink(outside.path(), directory.path().join("dir/link")).expect("nested link");
    let nested = WorkspacePath::parse("dir/link/file").expect("path");
    assert!(matches!(
        workspace.stat(&nested).await,
        Err(WorkspaceError::Symlink)
    ));
}
