use std::time::Duration;

use workspace::WorkspaceError;
use workspace::WorkspaceRoot;

#[test]
fn lease_holder_child() {
    if std::env::var_os("WORKSPACE_LEASE_CHILD").is_none() {
        return;
    }
    let project = std::env::var_os("WORKSPACE_LEASE_PROJECT").expect("project");
    let locks = std::env::var_os("WORKSPACE_LEASE_LOCKS").expect("locks");
    let signal = std::env::var_os("WORKSPACE_LEASE_SIGNAL").expect("signal");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let root = WorkspaceRoot::open(std::path::Path::new(&project))
            .await
            .expect("root");
        let _lease = root
            .try_lock_editing(std::path::Path::new(&locks))
            .await
            .expect("lease");
        std::fs::write(&signal, b"locked").expect("signal");
        if std::env::var_os("WORKSPACE_LEASE_CHILD_EXIT").is_some() {
            return;
        }
        tokio::time::sleep(Duration::from_secs(30)).await;
    });
}

#[tokio::test]
async fn lease_reacquired_after_process_exit() {
    let project = tempfile::tempdir().expect("project");
    let locks = tempfile::tempdir().expect("locks");
    let signal = project.path().join("child-signal");
    let root = WorkspaceRoot::open(project.path()).await.expect("root");
    let mut child = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", "lease::lease_holder_child", "--nocapture"])
        .env("WORKSPACE_LEASE_CHILD", "1")
        .env("WORKSPACE_LEASE_CHILD_EXIT", "1")
        .env("WORKSPACE_LEASE_PROJECT", project.path())
        .env("WORKSPACE_LEASE_LOCKS", locks.path())
        .env("WORKSPACE_LEASE_SIGNAL", &signal)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("child");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !signal.exists() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "child did not acquire the lease"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    child.wait().expect("child exit");
    tokio::time::sleep(Duration::from_millis(100)).await;
    root.try_lock_editing(locks.path())
        .await
        .expect("lease reacquired");
}

#[tokio::test]
async fn same_root_excludes_two_processes_with_different_data_roots() {
    let project = tempfile::tempdir().expect("project");
    let locks = tempfile::tempdir().expect("locks");
    let signal = project.path().join("child-signal");
    let root = WorkspaceRoot::open(project.path()).await.expect("root");

    let child = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", "lease::lease_holder_child", "--nocapture"])
        .env("WORKSPACE_LEASE_CHILD", "1")
        .env("WORKSPACE_LEASE_PROJECT", project.path())
        .env("WORKSPACE_LEASE_LOCKS", locks.path())
        .env("WORKSPACE_LEASE_SIGNAL", &signal)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("child");

    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !signal.exists() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "child did not acquire the lease"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    assert!(matches!(
        root.try_lock_editing(locks.path()).await,
        Err(WorkspaceError::ProjectInUse)
    ));
    let alias = project.path().with_extension("alias");
    std::os::unix::fs::symlink(project.path(), &alias).expect("alias");
    let alias_root = WorkspaceRoot::open(&alias).await.expect("alias root");
    assert!(matches!(
        alias_root.try_lock_editing(locks.path()).await,
        Err(WorkspaceError::ProjectInUse)
    ));
    std::fs::remove_file(&alias).expect("remove alias");

    let mut child = child;
    child.kill().expect("kill");
    child.wait().expect("wait");
    tokio::time::sleep(Duration::from_millis(100)).await;
    root.try_lock_editing(locks.path())
        .await
        .expect("lease reacquired");
}
